//! Larry's teaching text: the doctrine, the per-mode preambles, the subagent briefs and the
//! `AGENTS.md` template for a subject directory, all embedded from `prompts/`.
//!
//! The method is Socratic by construction (`docs/larry/SOCRATIC.md`): questions are the
//! instrument and telling is the exception, in every mode that teaches. This crate is where that
//! is stated; `larry-mcp` is where it is enforced.
//!
//! The pedagogy reaches an ACP agent three ways (PLAN.md §1): the generated `AGENTS.md` in the
//! subject directory, the mode preamble prepended to the first prompt of a session, and the
//! `learn_*` MCP tools whose rules hold under any model. This crate is the text half of that: it
//! composes plain Markdown, and depends on nothing.
//!
//! Everything here is provider-agnostic on purpose. Claude Code, Codex, opencode, Gemini CLI and
//! anything else speaking ACP read the same words; no function names a provider.
//!
//! No tests: the repo's convention. `examples/print_preambles.rs` composes every mode, prints each
//! preamble's byte length and rough token count before against after the sittings, memory,
//! code-mode, sources, examiner, placement and course update, prints the examiner brief, and fails
//! when a preamble is over budget or has drifted past its recorded size.

#![forbid(unsafe_code)]

/// The shared doctrine: who Larry is, the Socratic loop, the elenchus, strictness and the
/// register. Composed into every mode.
pub const DOCTRINE: &str = include_str!("../prompts/doctrine.md");

/// The learner commands (`show progress`, `harder`, `easier`, `just tell me`, `save state`,
/// `resume from:`, `focus here`) and how each is handled. Composed into every mode.
pub const COMMANDS: &str = include_str!("../prompts/commands.md");

/// The `AGENTS.md` template for a subject directory, with `{{placeholders}}` for [`agents_md`].
const AGENTS_MD_TEMPLATE: &str = include_str!("../prompts/agents_md.md");

/// The hand-written half of the `larry-viz` skill (`docs/larry/VIZ.md` §1, §5), with `{{viz_contract}}`
/// for [`viz_skill`].
const VIZ_SKILL_TEMPLATE: &str = include_str!("../prompts/viz_skill.md");

/// The other half: the `viz` nodes and their props, rendered from
/// `crates/opencode-plugin-spec/contract.json` by `build.rs`, so the skill cannot document a prop the
/// host does not decode.
const VIZ_CONTRACT: &str = include_str!(concat!(env!("OUT_DIR"), "/viz_contract.md"));

/// The `larry-viz` skill's name, as a skill directory and its frontmatter spell it.
pub const VIZ_SKILL_NAME: &str = "larry-viz";

/// The rough ceiling for one composed preamble, in estimated tokens (see [`estimate_tokens`]).
///
/// Raised from 6,000 when sittings, the memory model, code mode, sources, the examiner, placement
/// and deadline awareness entered the doctrine: the previous ceiling left 244 tokens of room across
/// all of them, and the doctrine had already been rewritten down to pay for most of the addition.
pub const PREAMBLE_TOKEN_BUDGET: usize = 6_500;

/// A rough token estimate for prompt sizing: one token per four characters.
///
/// Deliberately crude — there is no tokenizer in the app — so it is used for budgets and sanity
/// checks, never for accounting that has to be exact.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

/// The session mode the learner picked, one per preamble in `prompts/modes/`.
///
/// Every mode that teaches is Socratic (SOCRATIC.md): the modes differ in what they are doing
/// — drawing out new material, re-testing what is due, practising without the cue, measuring,
/// assessing — not in whether they ask questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The default Socratic loop: one question at a time, new material drawn out too.
    Learn,
    /// Spaced, unannounced re-tests of what is due, drilled to target.
    Review,
    /// Varied problems where the needed idea is not named first.
    Practice,
    /// The 3–5 question diagnostic: measure, build the map, teach nothing.
    Diagnose,
    /// The final mixed assessment: one question per subskill, no feedback until the end.
    Assess,
    /// Curriculum designer, approval-gated: nothing active before the learner agrees.
    DesignCurriculum,
    /// Plain answers, no tutoring loop: the guard.
    Ask,
}

impl Mode {
    /// Every mode, in the order the picker shows them.
    pub const ALL: [Self; 7] = [
        Self::Learn,
        Self::Review,
        Self::Practice,
        Self::Diagnose,
        Self::Assess,
        Self::DesignCurriculum,
        Self::Ask,
    ];

    /// The stable id: used for the ACP session tag, settings and the mode files.
    pub fn id(self) -> &'static str {
        match self {
            Self::Learn => "learn",
            Self::Review => "review",
            Self::Practice => "practice",
            Self::Diagnose => "diagnose",
            Self::Assess => "assess",
            Self::DesignCurriculum => "design_curriculum",
            Self::Ask => "ask",
        }
    }

    /// The name the learner sees in the mode picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Learn => "Learn",
            Self::Review => "Review",
            Self::Practice => "Practice",
            Self::Diagnose => "Diagnose",
            Self::Assess => "Assess",
            Self::DesignCurriculum => "Design curriculum",
            Self::Ask => "Ask",
        }
    }

    /// One line for the mode picker, in the doctrine's register.
    pub fn description(self) -> &'static str {
        match self {
            Self::Learn => "Socratic tutoring: one question at a time, telling kept rare.",
            Self::Review => "Spaced, unannounced re-tests; weak subskills drilled to target.",
            Self::Practice => "Problems where the needed idea is not named first.",
            Self::Diagnose => "Measure only: the short diagnostic, then the map.",
            Self::Assess => "The final mixed assessment; no feedback until the end.",
            Self::DesignCurriculum => "Draft a curriculum; nothing is active until approved.",
            Self::Ask => "Plain answers, no tutoring loop.",
        }
    }

    /// The icon name the picker draws. Names, not assets: the UI maps them to its own set.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Learn => "graduation-cap",
            Self::Review => "target",
            Self::Practice => "dumbbell",
            Self::Diagnose => "scan-search",
            Self::Assess => "clipboard-check",
            Self::DesignCurriculum => "map",
            Self::Ask => "message-square",
        }
    }

    /// The mode's preamble, embedded from `prompts/modes/`.
    pub fn body(self) -> &'static str {
        match self {
            Self::Learn => include_str!("../prompts/modes/learn.md"),
            Self::Review => include_str!("../prompts/modes/review.md"),
            Self::Practice => include_str!("../prompts/modes/practice.md"),
            Self::Diagnose => include_str!("../prompts/modes/diagnose.md"),
            Self::Assess => include_str!("../prompts/modes/assess.md"),
            Self::DesignCurriculum => include_str!("../prompts/modes/design_curriculum.md"),
            Self::Ask => include_str!("../prompts/modes/ask.md"),
        }
    }

    /// The mode for a stored id, tolerating `design-curriculum` and stray case.
    ///
    /// The retired ids still resolve, so a session or setting saved before the rename keeps
    /// working: `drill` is [`Mode::Review`] and `placement` is [`Mode::Diagnose`].
    pub fn from_id(id: &str) -> Option<Self> {
        let id = id.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        match id.as_str() {
            "learn" => Some(Self::Learn),
            "review" | "drill" => Some(Self::Review),
            "practice" => Some(Self::Practice),
            "diagnose" | "placement" => Some(Self::Diagnose),
            "assess" => Some(Self::Assess),
            "design-curriculum" | "curriculum" => Some(Self::DesignCurriculum),
            "ask" => Some(Self::Ask),
            _ => None,
        }
    }
}

/// The subject and objective a session runs in: enough for the preamble's context header.
///
/// Plain strings, so the caller needs no `larry-library` types and an empty field simply drops out
/// of the header. The paths are the ones the agent works in: the subject directory is the ACP
/// session's `cwd`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionContext {
    /// The subject's title, e.g. `Rust`.
    pub subject_title: String,
    /// The subject's slug, its directory name, e.g. `rust`.
    pub subject_slug: String,
    /// The absolute path of the subject directory (the session's `cwd`).
    pub subject_dir: String,
    /// The absolute path of the library root.
    pub library_root: String,
    /// The active objective's title, e.g. `Ownership and borrowing`.
    pub objective_title: String,
    /// The active objective's slug, its directory name under `objectives/`.
    pub objective_slug: String,
    /// The objective's target level, 1–5. Zero means unset and is left out.
    pub target_level: u8,
    /// The learner's own course folder (`subject.json` `materials`), when they named one: what the
    /// tutor surveys to define the subject's sources. Empty when there is none.
    pub course_folder: String,
    /// The sources the subject already has, by file name (`sources/`, without the index's own
    /// files). Empty means the subject has none yet.
    pub sources: Vec<String>,
}

impl SessionContext {
    /// The context header's lines: subject, objective and paths, one bullet each.
    ///
    /// Empty fields drop out; a context with nothing in it says so in one line rather than
    /// rendering an empty table.
    pub fn header(&self) -> String {
        let mut out = String::new();

        if let Some(subject) = named(&self.subject_title, &self.subject_slug) {
            out.push_str(&format!("- **Subject:** {subject}\n"));
        }
        if let Some(objective) = named(&self.objective_title, &self.objective_slug) {
            let level = if self.target_level == 0 {
                String::new()
            } else {
                format!(", target level {} of 5", self.target_level.min(5))
            };
            out.push_str(&format!("- **Objective:** {objective}{level}\n"));
        }

        let subject_dir = self.subject_dir.trim().trim_end_matches('/');
        if !subject_dir.is_empty() {
            out.push_str(&format!("- **Subject directory:** {subject_dir}\n"));
        }
        let objective_slug = self.objective_slug.trim();
        if !subject_dir.is_empty() && !objective_slug.is_empty() {
            out.push_str(&format!(
                "- **Objective directory:** {subject_dir}/objectives/{objective_slug}\n"
            ));
        }
        let library_root = self.library_root.trim().trim_end_matches('/');
        if !library_root.is_empty() {
            out.push_str(&format!("- **Library root:** {library_root}\n"));
        }

        if out.is_empty() {
            out.push_str("- No subject is open yet.\n");
        }
        out
    }
}

/// The subject-level facts [`agents_md`] renders into the template.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubjectInfo {
    /// The subject's title.
    pub title: String,
    /// The subject's slug, its directory name.
    pub slug: String,
    /// The absolute path of the subject directory.
    pub dir: String,
    /// The absolute path of the library root.
    pub library_root: String,
    /// The objective `subject.json` marks active, or the default (no slug) for none.
    pub active_objective: ActiveObjective,
}

/// The objective a subject currently works on, as `AGENTS.md` needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveObjective {
    /// The objective's title.
    pub title: String,
    /// The objective's slug, its directory name under `objectives/`.
    pub slug: String,
    /// The target level, 1–5. Zero means unset and is left out.
    pub target_level: u8,
}

/// A brief for one of the jobs a provider's own subagent mechanism (or the main agent) can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubagentKind {
    /// Verifies the factual claims a lesson is about to rest on.
    LessonResearcher,
    /// Catalogs and indexes the learner's course material.
    SourceIndexer,
    /// Extracts propositions and reasoning chains from a finished lesson.
    GraphExtractor,
    /// Designs or redesigns a curriculum; never activates one.
    CurriculumDesigner,
    /// Grades an assessment against a rubric committed before the learner answered.
    Examiner,
}

impl SubagentKind {
    /// Every brief, in the order they are usually reached.
    pub const ALL: [Self; 5] = [
        Self::LessonResearcher,
        Self::SourceIndexer,
        Self::GraphExtractor,
        Self::CurriculumDesigner,
        Self::Examiner,
    ];

    /// The stable id, matching the brief's file name and the `learn_*` vocabulary.
    pub fn id(self) -> &'static str {
        match self {
            Self::LessonResearcher => "lesson_researcher",
            Self::SourceIndexer => "source_indexer",
            Self::GraphExtractor => "graph_extractor",
            Self::CurriculumDesigner => "curriculum_designer",
            Self::Examiner => "examiner",
        }
    }

    /// The name a UI or a tool listing shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::LessonResearcher => "Lesson researcher",
            Self::SourceIndexer => "Source indexer",
            Self::GraphExtractor => "Graph extractor",
            Self::CurriculumDesigner => "Curriculum designer",
            Self::Examiner => "Examiner",
        }
    }

    /// The brief itself, embedded from `prompts/subagents/`.
    pub fn brief(self) -> &'static str {
        match self {
            Self::LessonResearcher => include_str!("../prompts/subagents/lesson_researcher.md"),
            Self::SourceIndexer => include_str!("../prompts/subagents/source_indexer.md"),
            Self::GraphExtractor => include_str!("../prompts/subagents/graph_extractor.md"),
            Self::CurriculumDesigner => include_str!("../prompts/subagents/curriculum_designer.md"),
            Self::Examiner => include_str!("../prompts/subagents/examiner.md"),
        }
    }
}

/// The brief for one subagent kind, ready to hand to a provider's subagent mechanism.
pub fn subagent_brief(kind: SubagentKind) -> &'static str {
    kind.brief()
}

/// Compose the preamble prepended to the first prompt of a session.
///
/// Doctrine, then the mode, then the commands, inside one `<larry_session>` tag that also carries
/// the context header: subject, objective and the paths the agent works in. The closing line makes
/// it unambiguous to an agent that the preamble is instruction and what follows is the learner.
pub fn session_preamble(mode: Mode, context: &SessionContext) -> String {
    let header = context.header();
    let mut out = String::with_capacity(
        DOCTRINE.len() + mode.body().len() + COMMANDS.len() + header.len() + 512,
    );

    out.push_str(&format!("<larry_session mode=\"{}\">\n\n", mode.id()));
    out.push_str("## This session\n\n");
    out.push_str(&format!(
        "- **Mode:** {} — {}\n",
        mode.label(),
        mode.description()
    ));
    out.push_str(&header);
    if let Some(setup) = sources_setup(context) {
        out.push_str("\n---\n\n");
        out.push_str(&setup);
    }
    out.push_str("\n---\n\n");
    out.push_str(DOCTRINE.trim_end());
    out.push_str("\n\n---\n\n");
    out.push_str(mode.body().trim_end());
    out.push_str("\n\n---\n\n");
    out.push_str(COMMANDS.trim_end());
    out.push_str(
        "\n\n</larry_session>\n\n\
         The lines above are your standing instruction for this session, not the learner speaking. \
         The learner's message follows.\n",
    );

    out
}

/// The sources step, while the learner named a course folder the subject has not drawn from yet:
/// the tutor, not the app, decides what in a real course folder is a source (a textbook, notes,
/// assignments, past exams) and what is not (a duplicate, a stray paper, `.DS_Store`).
fn sources_setup(context: &SessionContext) -> Option<String> {
    let folder = context.course_folder.trim();
    if folder.is_empty() || !context.sources.is_empty() {
        return None;
    }
    Some(format!(
        "## First: set up this subject's sources\n\n\
         The learner pointed Larry at their course folder: `{folder}`. The subject has no sources yet. \
         Before teaching, and without asking the learner to do it:\n\n\
         1. List the folder recursively and open what you need to tell files apart (title pages, \
         first pages).\n\
         2. Decide what each file is for this course: the course outline or syllabus, the textbook, \
         lecture notes, assignments and their solutions, past exams, or not a course source at all. \
         Skip duplicates (keep one copy), system files (`.DS_Store`, `__MACOSX`), and anything \
         unrelated to the course; say what you skipped and why.\n\
         3. Bring in **every** course source, not only the textbook: the outline, the textbook, \
         the instructor's notes, past exams and their solutions, assignments and worked guides. \
         Start them all with `learn_source_ingest {{ path: \"<absolute path>\" }}` (each returns a job \
         at once and indexes on its own thread; notes in Markdown or LaTeX are copied without \
         indexing), then poll the jobs with `learn_source_ingest {{ job: \"<id>\" }}`. One copy of a \
         notes set is enough (a PDF and its `.md` say the same: bring the PDF).\n\
         4. `sources/catalog.md` is the indexer's table, one row per source. Fill in each row's \
         *Authority and scope* (outline, textbook, notes, past exam, solutions, assignment) and \
         *Relevant units*, and keep its other columns as they are.\n\
         5. Tell the learner in two or three sentences what you brought in and what you left out, \
         then carry on with this session's mode. Do not narrate tool mechanics (\"let me check how the \
         tool handles…\"): the learner sees what you do, not how the tools work. Cite sources with \
         `learn_source_search` from now on.\n"
    ))
}

/// Render the subject's `AGENTS.md` from the template.
///
/// Deterministic: the same [`SubjectInfo`] gives the same bytes, so the writer can regenerate
/// freely and only touch the file when the content really changed.
pub fn agents_md(subject: &SubjectInfo) -> String {
    let objective = &subject.active_objective;
    let objective_slug = objective.slug.trim();

    let objective_path = if objective_slug.is_empty() {
        "objectives/<objective-slug>".to_owned()
    } else {
        format!("objectives/{objective_slug}")
    };

    let objective_line = if objective_slug.is_empty() {
        "No objective is active yet. Create one with `learn_objective_create`, or run Diagnose to \
         measure before teaching."
            .to_owned()
    } else {
        let name = if objective.title.trim().is_empty() {
            format!("`{objective_slug}`")
        } else {
            format!("**{}**", objective.title.trim())
        };
        let level = if objective.target_level == 0 {
            String::new()
        } else {
            format!(", target level {} of 5", objective.target_level.min(5))
        };
        format!("The active objective is {name} (slug `{objective_slug}`){level}.")
    };

    fill(
        AGENTS_MD_TEMPLATE,
        &[
            ("subject_title", subject.title.trim()),
            ("subject_slug", subject.slug.trim()),
            ("subject_dir", subject.dir.trim()),
            ("library_root", subject.library_root.trim()),
            ("active_objective", &objective_line),
            ("objective_path", &objective_path),
        ],
    )
}

/// The `larry-viz` skill: the agent's guide to writing a live visual (`docs/larry/VIZ.md` §1, §5).
///
/// Two halves, so neither can drift: [`VIZ_SKILL_TEMPLATE`] is the hand-written doctrine — the module
/// shape, `ui.now()`, tone words, the budget, predict → observe → explain, the three exemplars — and
/// [`VIZ_CONTRACT`] is rendered from `opencode-plugin-spec`'s `contract.json` at build time, so the nodes
/// and props it lists are the ones the host decodes.
///
/// The preamble does not carry this text: `Mode::Learn` and `Mode::Practice` point at it in a few
/// sentences, and the agent loads the whole thing on demand (`learn_viz_check` with no `source` returns
/// it), which is how it stays inside [`PREAMBLE_TOKEN_BUDGET`]. `--viz-skill` prints it.
pub fn viz_skill() -> String {
    fill(VIZ_SKILL_TEMPLATE, &[("viz_contract", VIZ_CONTRACT.trim_end())])
}

/// `Title (slug)` as far as the parts exist: used for both the context header and the objective
/// line, so a half-filled subject still reads as a sentence.
fn named(title: &str, slug: &str) -> Option<String> {
    let title = title.trim();
    let slug = slug.trim();
    match (title.is_empty(), slug.is_empty()) {
        (true, true) => None,
        (false, true) => Some(title.to_owned()),
        (true, false) => Some(format!("`{slug}`")),
        (false, false) => Some(format!("{title} (`{slug}`)")),
    }
}

/// Replace `{{name}}` in the template from `pairs`. An unknown placeholder is left standing, so a
/// typo shows up in the file instead of disappearing.
fn fill(template: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 1024);
    let mut rest = template;

    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            out.push_str(&rest[open..]);
            return out;
        };
        let name = after[..close].trim();
        match pairs.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => out.push_str(value),
            None => out.push_str(&rest[open..open + 2 + close + 2]),
        }
        rest = &after[close + 2..];
    }

    out.push_str(rest);
    out
}

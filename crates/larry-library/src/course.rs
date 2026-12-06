//! VISION P3: the course is a first-class object — `subject.json`'s `course`, and the course method.
//!
//! A subject is a course, not a chat: a syllabus, exams and deadlines with a scope, the study time
//! the learner actually has, and a profile of its own (quiz style, language, notation, code mode,
//! the model per role). Every field is optional, so a `subject.json` written before the course
//! existed parses unchanged:
//!
//! ```json
//! "course": {
//!   "syllabus": "sources/syllabus.pdf",
//!   "exams": [{"title": "Midterm 1", "date": "2026-12-15", "kind": "exam",
//!              "scope": ["linear-maps"]}],
//!   "weekly_minutes": 120,
//!   "profile": {"quiz_style": "adaptive", "code_mode": "alongside",
//!               "models": {"tutor": {"provider": "opencode", "model": "claude-sonnet-4-5"}}}
//! }
//! ```
//!
//! Dates are plain `YYYY-MM-DD` days: a deadline is a day, and the learner's calendar decides
//! where that day starts, so there is no time and no timezone to get wrong.
//!
//! The **course method** — the route and notation the learner's own materials use, per subskill —
//! belongs on the spine, not in the subject's settings, so it is a list in
//! `curriculum/course-method.json`. **Feasibility** is computed, never stored: [`feasibility`]
//! answers whether the deadlines fit the weekly budget, and the curriculum designer reads it and
//! proposes cuts instead of silently cramming.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::date;
use crate::error::{Error, Result};
use crate::paths;
use crate::skillmap::SkillMap;

/// The budget a course is assumed to have when the learner has not said, in minutes per week.
pub const DEFAULT_WEEKLY_MINUTES: u32 = 120;

/// `subject.json`'s `course` block.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Course {
    /// The syllabus: a path (usually under `sources/`) or free text naming where the course comes
    /// from. The knowledge base ingests the file; the tutor only needs the pointer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syllabus: Option<String>,
    /// Exams, assignments and quizzes, each with the day it is due and what it covers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exams: Vec<Deadline>,
    /// The study time the learner actually has, in minutes per week. Absent means
    /// [`DEFAULT_WEEKLY_MINUTES`] when feasibility is computed, not "unlimited".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_minutes: Option<u32>,
    /// The subject's own profile, which settings that are global cannot express.
    #[serde(default, skip_serializing_if = "SubjectProfile::is_default")]
    pub profile: SubjectProfile,
}

impl Course {
    /// An empty course: no syllabus, no deadlines, the default profile.
    pub fn new() -> Self {
        Self::default()
    }

    /// The weekly budget, falling back to [`DEFAULT_WEEKLY_MINUTES`].
    pub fn weekly_minutes(&self) -> u32 {
        self.weekly_minutes.unwrap_or(DEFAULT_WEEKLY_MINUTES)
    }

    /// The syllabus file on disk, when the syllabus names one: resolved against the subject
    /// directory and then against `sources/`, so both spellings find the same file. Free text names
    /// no file and resolves to `None`.
    pub fn syllabus_path(&self, subject_dir: &Path) -> Option<PathBuf> {
        let raw = self.syllabus.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        let direct = subject_dir.join(raw);
        if direct.exists() {
            return Some(direct);
        }
        let under_sources = subject_dir.join("sources").join(raw);
        under_sources.exists().then_some(under_sources)
    }

    /// Every deadline still ahead (today included), soonest first.
    pub fn upcoming(&self, today: &str) -> Vec<&Deadline> {
        let mut ahead: Vec<&Deadline> = self
            .exams
            .iter()
            .filter(|deadline| deadline.days_from(today).is_some_and(|days| days >= 0))
            .collect();
        ahead.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.title.cmp(&b.title)));
        ahead
    }

    /// Check the block before it is written: every date parses and the budget is usable.
    pub fn validate(&self) -> Result<()> {
        for deadline in &self.exams {
            deadline.validate()?;
        }
        if self.weekly_minutes == Some(0) {
            return Err(Error::Invalid(
                "a course with no study time per week cannot be planned: drop weekly_minutes \
                 (absence means the default) or set a real budget"
                    .to_owned(),
            ));
        }
        Ok(())
    }
}

/// What kind of commitment a deadline is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeadlineKind {
    /// A sit-down exam.
    Exam,
    /// A piece of work handed in.
    Assignment,
    /// A short in-term test.
    Quiz,
    /// Anything else on the learner's calendar.
    #[default]
    Other,
}

impl DeadlineKind {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exam => "exam",
            Self::Assignment => "assignment",
            Self::Quiz => "quiz",
            Self::Other => "other",
        }
    }

    /// Read a token back; unknown text is `None`.
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim() {
            "exam" => Some(Self::Exam),
            "assignment" => Some(Self::Assignment),
            "quiz" => Some(Self::Quiz),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// One exam, assignment or quiz, and what it covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deadline {
    /// What the learner calls it.
    pub title: String,
    /// The day it is due, `YYYY-MM-DD`.
    pub date: String,
    /// What kind of commitment it is.
    #[serde(default)]
    pub kind: DeadlineKind,
    /// Curriculum unit ids or subskill ids. Empty means the whole course, which is what a final
    /// exam covers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
}

impl Deadline {
    /// A deadline, with its title and date trimmed and its date checked.
    pub fn new(title: &str, date: &str, kind: DeadlineKind, scope: Vec<String>) -> Result<Self> {
        let deadline = Self {
            title: title.trim().to_owned(),
            date: date.trim().to_owned(),
            kind,
            scope: scope
                .into_iter()
                .map(|entry| entry.trim().to_owned())
                .filter(|entry| !entry.is_empty())
                .collect(),
        };
        deadline.validate()?;
        Ok(deadline)
    }

    /// Check the title and the date.
    pub fn validate(&self) -> Result<()> {
        if self.title.trim().is_empty() {
            return Err(Error::Invalid("a deadline needs a title".to_owned()));
        }
        if date::parse_ymd(&self.date).is_none() {
            return Err(Error::Invalid(format!(
                "deadline '{}': '{}' is not a YYYY-MM-DD date",
                self.title, self.date
            )));
        }
        Ok(())
    }

    /// Whole days from `today` to the deadline: `0` today, negative once it has passed.
    pub fn days_from(&self, today: &str) -> Option<i64> {
        date::days_between(today, &self.date)
    }
}

/// How the tutor puts a question, by level: VISION P3's "adaptive MC→recall escalation by level".
///
/// Recognition is a weaker instrument than recall, so a choice question only belongs where the
/// subskill is still being introduced; above [`RECALL_FROM_LEVEL`] the learner writes the answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuizStyle {
    /// Multiple choice at low levels, free recall as the level rises (the default).
    #[default]
    Adaptive,
    /// Free recall at every level.
    RecallFirst,
    /// Choices at every level, where the vocabulary itself is the point.
    ChoiceFirst,
}

/// The level at which [`QuizStyle::Adaptive`] stops offering choices.
pub const RECALL_FROM_LEVEL: u8 = 3;

impl QuizStyle {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::RecallFirst => "recall_first",
            Self::ChoiceFirst => "choice_first",
        }
    }

    /// Read a token back; unknown text is `None`.
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim() {
            "adaptive" => Some(Self::Adaptive),
            "recall_first" => Some(Self::RecallFirst),
            "choice_first" => Some(Self::ChoiceFirst),
            _ => None,
        }
    }

    /// Whether a question at `level` may offer choices.
    pub fn offers_choices(self, level: u8) -> bool {
        match self {
            Self::Adaptive => level < RECALL_FROM_LEVEL,
            Self::RecallFirst => false,
            Self::ChoiceFirst => true,
        }
    }
}

/// Whether the learning API is reachable as code, and how (CODEMODE.md §11.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeMode {
    /// The direct tools and `learn_code` are both offered (the default).
    #[default]
    Alongside,
    /// Only `learn_code`, for providers whose direct tool surface is too large.
    Only,
    /// The direct tools only.
    Off,
}

impl CodeMode {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alongside => "alongside",
            Self::Only => "only",
            Self::Off => "off",
        }
    }

    /// Read a token back; unknown text is `None`.
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim() {
            "alongside" => Some(Self::Alongside),
            "only" => Some(Self::Only),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// Which provider and model one role runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModel {
    /// The ACP provider, e.g. `opencode`.
    pub provider: String,
    /// The model id the provider knows.
    pub model: String,
}

impl ProviderModel {
    /// Parse the `provider:model` spelling settings use, splitting on the first `:` or `/`.
    pub fn from_spec(spec: &str) -> Option<Self> {
        let spec = spec.trim();
        let at = spec.find([':', '/'])?;
        let (provider, model) = (spec[..at].trim(), spec[at + 1..].trim());
        if provider.is_empty() || model.is_empty() {
            return None;
        }
        Some(Self {
            provider: provider.to_owned(),
            model: model.to_owned(),
        })
    }

    /// The `provider:model` spelling.
    pub fn spec(&self) -> String {
        format!("{}:{}", self.provider, self.model)
    }
}

/// The model per role, so one subject can be taught by one provider and examined by another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roles {
    /// The model that teaches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tutor: Option<ProviderModel>,
    /// The independent examiner (VISION P7); absent means the tutor grades alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examiner: Option<ProviderModel>,
    /// The model that chunks and indexes the sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexer: Option<ProviderModel>,
}

impl Roles {
    /// Whether no role has a model of its own.
    pub fn is_empty(&self) -> bool {
        self.tutor.is_none() && self.examiner.is_none() && self.indexer.is_none()
    }
}

/// A subject's own profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectProfile {
    /// How questions are put, by level.
    #[serde(default)]
    pub quiz_style: QuizStyle,
    /// The language the tutor teaches in, when it is not the library's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The notation the course uses (`Leibniz`, `SI`), which the tutor must follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notation: Option<String>,
    /// Whether the learning API is reachable as code.
    #[serde(default)]
    pub code_mode: CodeMode,
    /// The model per role.
    #[serde(default, skip_serializing_if = "Roles::is_empty")]
    pub models: Roles,
}

impl Default for SubjectProfile {
    fn default() -> Self {
        Self {
            quiz_style: QuizStyle::Adaptive,
            language: None,
            notation: None,
            code_mode: CodeMode::Alongside,
            models: Roles::default(),
        }
    }
}

impl SubjectProfile {
    /// Whether the profile is the default in every field, so it can be left out of the file.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

/// The route and notation the course uses for one subskill (VISION P3, "Course method").
///
/// This is not a setting but the learner's own materials, so the tutor must follow the route when
/// it teaches and grade what the route says is correct. It lives beside the skill map, keyed by
/// subskill id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseMethod {
    /// The skill-map subskill this row teaches.
    pub subskill: String,
    /// The route the course takes: "derive the inverse before the algorithm", "proof first".
    pub route: String,
    /// The notation the course writes it in, when it differs from the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notation: Option<String>,
    /// Where in the syllabus it comes from: "§3.6, p. 278".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// The file the course method lives in, inside `<subject>/curriculum/`.
pub const COURSE_METHOD_FILE: &str = "course-method.json";

/// The envelope `course-method.json` is written in, versioned so a later shape can be read beside
/// this one instead of guessed at. A bare JSON array is read too, because that is easier to write
/// by hand.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CourseMethodsFile {
    version: u32,
    methods: Vec<CourseMethod>,
    updated: String,
}

/// `<subject>/curriculum/course-method.json`.
pub fn course_method_path(subject_dir: &Path) -> PathBuf {
    subject_dir.join("curriculum").join(COURSE_METHOD_FILE)
}

/// The course method on disk, empty when the file is not there yet.
pub fn read_course_methods(subject_dir: &Path) -> Result<Vec<CourseMethod>> {
    let path = course_method_path(subject_dir);
    let Some(text) = paths::read_to_string_opt(&path)? else {
        return Ok(Vec::new());
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    if let Ok(file) = serde_json::from_str::<CourseMethodsFile>(&text) {
        return Ok(file.methods);
    }
    serde_json::from_str::<Vec<CourseMethod>>(&text)
        .or_else(|_| serde_json::from_str::<CourseMethodsFile>(&text).map(|file| file.methods))
        .map_err(|e| Error::json(&path, e))
}

/// Write the course method atomically, one row per subskill: a repeated subskill keeps the last
/// row, so a caller can patch one entry and hand the whole list back.
pub fn save_course_methods(subject_dir: &Path, methods: &[CourseMethod]) -> Result<PathBuf> {
    let now = date::now_rfc3339();
    save_course_methods_at(subject_dir, methods, &now)
}

/// [`save_course_methods`] with the file's `updated` taken from `now` (RFC 3339).
pub fn save_course_methods_at(
    subject_dir: &Path,
    methods: &[CourseMethod],
    now: &str,
) -> Result<PathBuf> {
    let mut kept: Vec<CourseMethod> = Vec::new();
    for method in methods {
        let mut row = method.clone();
        row.subskill = method.subskill.trim().to_owned();
        if row.subskill.is_empty() || row.route.trim().is_empty() {
            return Err(Error::Invalid(
                "a course method needs a subskill and a route".to_owned(),
            ));
        }
        kept.retain(|existing| existing.subskill != row.subskill);
        kept.push(row);
    }
    let path = course_method_path(subject_dir);
    paths::write_json(
        &path,
        &CourseMethodsFile {
            version: 1,
            methods: kept,
            updated: now.to_owned(),
        },
    )?;
    Ok(path)
}

/// The method for one subskill, when the course wrote one.
pub fn method_for<'a>(methods: &'a [CourseMethod], subskill: &str) -> Option<&'a CourseMethod> {
    methods.iter().find(|row| row.subskill == subskill)
}

/// The minutes one level step is assumed to take: two graded checks (one prompted, one not) plus
/// the lesson that makes them possible, about one sitting at the default length.
///
/// It is a planning constant, not a measurement. The designer's schedule is only as good as this
/// number and it is the one to tune when sittings consistently over- or under-run; the library
/// does not learn it from evidence, because a schedule that moves under the learner mid-term is
/// worse than a slightly wrong constant.
pub const MINUTES_PER_LEVEL_STEP: u32 = 45;

/// How much slack over the estimated need still counts as `tight`, in per cent.
pub const TIGHT_SLACK_PERCENT: u32 = 25;

/// Whether a deadline's work fits the time available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Enough time, with more than [`TIGHT_SLACK_PERCENT`] to spare.
    OnTrack,
    /// Enough time, but a slip (an abandoned sitting, a bad week) makes it not.
    Tight,
    /// Not enough time, even if every sitting lands.
    Infeasible,
}

impl Verdict {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnTrack => "on_track",
            Self::Tight => "tight",
            Self::Infeasible => "infeasible",
        }
    }
}

/// One deadline checked against the skill maps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadlineFeasibility {
    /// The deadline itself.
    pub deadline: Deadline,
    /// Days from the day it was asked about to the deadline.
    pub days_left: i64,
    /// Every subskill the scope names, by id.
    pub subskills_in_scope: Vec<String>,
    /// The ids in scope still below the map's target level.
    pub below_target: Vec<String>,
    /// Estimated minutes to lift the below-target subskills to target.
    pub est_minutes_needed: u32,
    /// Minutes the weekly budget gives in the days that are left.
    pub minutes_available: u32,
    /// The verdict.
    pub verdict: Verdict,
    /// The subskills to drop, most minutes first, when the verdict is not `on_track`.
    pub propose_cut: Vec<String>,
    /// The minutes those cuts save.
    pub propose_cut_minutes: u32,
}

impl DeadlineFeasibility {
    /// The one-line report the dashboard and the designer both read.
    pub fn render_line(&self) -> String {
        format!(
            "{} ({}, {} in {}d): {} in scope, {} below target, {} min needed, {} min available, {}",
            self.deadline.title,
            self.deadline.kind.as_str(),
            self.deadline.date,
            self.days_left,
            self.subskills_in_scope.len(),
            self.below_target.len(),
            self.est_minutes_needed,
            self.minutes_available,
            self.verdict.as_str()
        )
    }

    /// The cut advice, when there is any.
    pub fn render_cut(&self) -> Option<String> {
        if self.propose_cut.is_empty() {
            return None;
        }
        let after = self
            .est_minutes_needed
            .saturating_sub(self.propose_cut_minutes);
        let fit = if after <= self.minutes_available {
            "fits".to_owned()
        } else {
            format!(
                "still {} min short",
                after.saturating_sub(self.minutes_available)
            )
        };
        Some(format!(
            "cut {} (saves {} min): {}",
            self.propose_cut.join(", "),
            self.propose_cut_minutes,
            fit
        ))
    }
}

/// Every deadline of a course, checked against the skill maps on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feasibility {
    /// The day it was asked about, `YYYY-MM-DD`.
    pub today: String,
    /// The weekly budget it was asked against.
    pub weekly_minutes: u32,
    /// One entry per deadline still ahead, soonest first.
    pub per_deadline: Vec<DeadlineFeasibility>,
}

impl Feasibility {
    /// Whether any deadline does not fit.
    pub fn any_infeasible(&self) -> bool {
        self.per_deadline
            .iter()
            .any(|deadline| deadline.verdict == Verdict::Infeasible)
    }

    /// The worst verdict across the deadlines.
    pub fn worst(&self) -> Verdict {
        self.per_deadline
            .iter()
            .map(|deadline| deadline.verdict)
            .max()
            .unwrap_or(Verdict::OnTrack)
    }

    /// The block the dashboard shows: the budget, one line per deadline, then the cuts.
    pub fn render(&self) -> String {
        let mut out = format!(
            "feasibility for {} at {} min/week\n",
            self.today, self.weekly_minutes
        );
        if self.per_deadline.is_empty() {
            out.push_str("  no deadlines ahead\n");
            return out;
        }
        for deadline in &self.per_deadline {
            out.push_str("  ");
            out.push_str(&deadline.render_line());
            out.push('\n');
            if let Some(cut) = deadline.render_cut() {
                out.push_str("    ");
                out.push_str(&cut);
                out.push('\n');
            }
        }
        out
    }
}

/// Check a course's deadlines against the skill maps handed in.
///
/// One pass per deadline still ahead. The **scope** names subskills: an entry matches a subskill's
/// id, its parent's id (the curriculum unit) or the map's topic slug, and an empty scope means the
/// whole course; a subskill id in two objectives is counted once, at the first map's level.
/// **Minutes needed** is the remaining level steps (target − level, summed) times
/// [`MINUTES_PER_LEVEL_STEP`]. **Minutes available** is the weekly budget pro-rated over the days
/// left (`weekly × days / 7`), so a ten-day run-up carries one week and three sevenths and a
/// deadline today carries none. The **verdict** is `infeasible` when the need exceeds the budget,
/// `tight` when the budget is less than [`TIGHT_SLACK_PERCENT`] over it, `on_track` otherwise.
/// **propose_cut** drops the most expensive subskills first until the rest fits and keeps at least
/// one, so a cut is a smaller course rather than no course; when even that does not fit the verdict
/// stays `infeasible` and the cut list says so.
///
/// Nothing here is stored: the same inputs give the same report, which is what lets the designer
/// and the learner argue about a plan without the plan drifting under them.
pub fn feasibility(course: &Course, maps: &[&SkillMap], today: &str) -> Feasibility {
    let weekly_minutes = course.weekly_minutes();
    let per_deadline = course
        .upcoming(today)
        .into_iter()
        .map(|deadline| deadline_feasibility(deadline, maps, weekly_minutes, today))
        .collect();
    Feasibility {
        today: today.to_owned(),
        weekly_minutes,
        per_deadline,
    }
}

/// One subskill's remaining work, for the cut list.
#[derive(Debug, Clone)]
struct Gap {
    id: String,
    steps: u32,
}

impl Gap {
    fn minutes(&self) -> u32 {
        self.steps.saturating_mul(MINUTES_PER_LEVEL_STEP)
    }
}

/// One deadline's answer.
fn deadline_feasibility(
    deadline: &Deadline,
    maps: &[&SkillMap],
    weekly_minutes: u32,
    today: &str,
) -> DeadlineFeasibility {
    let days_left = deadline.days_from(today).unwrap_or(0).max(0);
    let budget = u64::from(weekly_minutes) * u64::try_from(days_left).unwrap_or(0) / 7;
    let minutes_available = u32::try_from(budget).unwrap_or(u32::MAX);
    let (subskills_in_scope, gaps) = scoped_gaps(deadline, maps);
    let needed = gaps
        .iter()
        .fold(0u32, |sum, gap| sum.saturating_add(gap.minutes()));
    let below_target = gaps
        .iter()
        .filter(|gap| gap.steps > 0)
        .map(|gap| gap.id.clone())
        .collect();
    let verdict = verdict(needed, minutes_available);
    let (propose_cut, propose_cut_minutes) = match verdict {
        Verdict::OnTrack => (Vec::new(), 0),
        Verdict::Tight | Verdict::Infeasible => cuts(&gaps, minutes_available),
    };
    DeadlineFeasibility {
        deadline: deadline.clone(),
        days_left,
        subskills_in_scope,
        below_target,
        est_minutes_needed: needed,
        minutes_available,
        verdict,
        propose_cut,
        propose_cut_minutes,
    }
}

/// The subskills a deadline's scope names, each with the level steps it still needs.
fn scoped_gaps(deadline: &Deadline, maps: &[&SkillMap]) -> (Vec<String>, Vec<Gap>) {
    let mut in_scope: Vec<String> = Vec::new();
    let mut gaps: Vec<Gap> = Vec::new();
    for map in maps {
        let topic = paths::slugify(&map.topic);
        let whole_map = deadline.scope.is_empty()
            || deadline
                .scope
                .iter()
                .any(|entry| paths::slugify(entry) == topic);
        for subskill in &map.subskills {
            let named = whole_map
                || deadline.scope.iter().any(|entry| {
                    *entry == subskill.id
                        || subskill
                            .parent
                            .as_deref()
                            .is_some_and(|parent| parent == entry.as_str())
                });
            if !named || in_scope.contains(&subskill.id) {
                continue;
            }
            in_scope.push(subskill.id.clone());
            gaps.push(Gap {
                id: subskill.id.clone(),
                steps: u32::from(map.target_level.saturating_sub(subskill.level)),
            });
        }
    }
    (in_scope, gaps)
}

/// The verdict for one deadline.
fn verdict(needed: u32, available: u32) -> Verdict {
    if needed == 0 {
        return Verdict::OnTrack;
    }
    if available < needed {
        return Verdict::Infeasible;
    }
    if u64::from(available) * 100 < u64::from(needed) * u64::from(100 + TIGHT_SLACK_PERCENT) {
        Verdict::Tight
    } else {
        Verdict::OnTrack
    }
}

/// The subskills to drop until the rest fits `available` minutes, most expensive first, and the
/// minutes those cuts save. At least one always stays: a cut makes the deadline smaller, it does
/// not cancel it.
fn cuts(gaps: &[Gap], available: u32) -> (Vec<String>, u32) {
    let mut ranked: Vec<&Gap> = gaps.iter().filter(|gap| gap.steps > 0).collect();
    ranked.sort_by(|a, b| b.minutes().cmp(&a.minutes()).then_with(|| a.id.cmp(&b.id)));
    let mut left = ranked
        .iter()
        .fold(0u32, |sum, gap| sum.saturating_add(gap.minutes()));
    let mut saved = 0u32;
    let mut dropped = Vec::new();
    for (index, gap) in ranked.iter().enumerate() {
        if left <= available || ranked.len().saturating_sub(index) <= 1 {
            break;
        }
        left = left.saturating_sub(gap.minutes());
        saved = saved.saturating_add(gap.minutes());
        dropped.push(gap.id.clone());
    }
    (dropped, saved)
}

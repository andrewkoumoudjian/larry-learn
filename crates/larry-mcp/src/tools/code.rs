//! `learn_code` and `learn_code_help`: Larry's learning API as code, plus the same tool surface a
//! model needs to read it.
//!
//! One script runs in the sandbox `larry-codemode` owns, against the subject this session is scoped
//! to, and only what the script returns comes back. The pedagogy does not move: every binding
//! delegates to `larry-library`, so `can_raise`, the level rules and the plan DAG are the same ones
//! the direct tools use, and no binding accepts a verdict (CODEMODE.md §6.3, §11).
//!
//! **Why the API is split in two tools.** A model reads tool descriptions up front, so `learn_code`'s
//! description carries a compact namespace summary (one line per call) and `learn_code_help` returns
//! the generated `larry.d.ts` whole or by section: Anthropic's progressive disclosure, at zero cost
//! until a model asks. The `.d.ts` is the authority; the summary is the index.
//!
//! **Why the setting is read here.** `subject.json`'s course profile names `code_mode`
//! (`alongside` | `only` | `off`, CODEMODE.md §11.5). [`setting`] reads it per call so a subject
//! whose profile changed is honoured on the next `tools/list`, and [`visible`] holds the one table of
//! which tool appears under which setting.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use larry_codemode::{Budget, CodeMode};
use larry_library::Subject;
use larry_library::course::CodeMode as ProfileCodeMode;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

/// The budget a script gets: three seconds of wall time, a 32 MiB heap, a 128 KiB script and a
/// 256 KiB result.
///
/// The spike's one second proved tight in ordinary use (a first write measured 27–30 ms at load 14,
/// and a script may read four files before it logs), so the default is three. This constant is the
/// knob: a settings page that wants it per subject adds a field beside `Config::ask_timeout` and
/// passes it here, and `CodeMode::run` already takes the budget as an argument for exactly that.
pub const DEFAULT_BUDGET: Budget = Budget {
    time_ms: 3_000,
    slice_ms: 3_000,
    memory_bytes: 32 << 20,
    source_bytes: 128 << 10,
    output_bytes: 256 << 10,
};

/// The two tools code mode adds; the ones `off` hides.
pub const CODE_TOOLS: [&str; 2] = ["learn_code", "learn_code_help"];

/// The direct tools `only` hides because code mode covers them (CODEMODE.md §11.4).
///
/// Deliberately *not* here: `learn_ask` (blocks on the learner), `learn_grade`, `learn_explain`,
/// `learn_phase`, `learn_skillmap_update`, `learn_objective_create`, `learn_skillmap_init`,
/// `learn_conclude`, `learn_lesson_save` and the state tools. Those are verdicts the learner sees, or
/// the elenchus gate, and §11.2 keeps them direct under every setting.
pub const MOVED_BEHIND_CODE: [&str; 6] = [
    "learn_context",
    "learn_review_due",
    "learn_plan_set",
    "learn_plan_advance",
    "learn_problem",
    "learn_graph_add",
];

/// The tools that only exist in code mode.
pub const TOOL: Tool = Tool {
    name: "learn_code",
    title: "Run a script against the learning API",
    description: DESCRIPTION,
    schema,
    run,
    read_only: false,
};

/// The API reference, whole or by section.
pub const HELP: Tool = Tool {
    name: "learn_code_help",
    title: "Read the code-mode API",
    description: "Returns Larry's generated `larry.d.ts`: the whole API when called with no argument, \
                  one section when named — `types` for the interfaces, `api` for every signature at \
                  once, or a namespace (`skillmap`, `evidence`, `review`, `plan`, `problems`, `graph`, \
                  `lesson`, `kb`). Use it before a script that needs exact field names, or when \
                  `learn_code` refuses a call and you want the signature. Read-only.",
    schema: help_schema,
    run: help,
    read_only: true,
};

/// What the model reads before writing a script: the contract first, then one line per call.
///
/// The full `.d.ts` is 20 KB, which is a large tool description for every session; this is the index,
/// and `learn_code_help()` is the reference.
const DESCRIPTION: &str = "\
Runs one TypeScript script against Larry's library and returns what the script returns. One call reads \
the map, the due queue and the plan, filters them in the sandbox, and logs two lines: only the result \
and the logs come back, so filter before returning. Top-level `await` and `return` work. Nothing here \
grades, records evidence, tells the learner something, raises a level, changes a phase or creates an \
objective — those are the direct tools, because they are verdicts the learner sees. A refused call \
throws a `LarryRule` error whose message says what to write instead, with suggestions. \
`learn_code_help()` returns the full `larry.d.ts`; `learn_code_help(\"plan\")` returns one namespace.

API (signatures for the task at hand; every type is in `learn_code_help(\"types\")`):

larry.context(): LarryContext — subject, active objective, phase, target level, last sitting, kb status.
larry.skillmap.get(objective?) — every subskill: level, memory, due dates, misconceptions, prerequisites, and `nextRaise` (the library's own answer to whether the next level is earned).
larry.evidence.list({ subskill?, sinceLastChange?, limit?, objective? }) — the answers already recorded, each with `spaced` and `countable`. Read-only.
larry.evidence.misconceptions({ subskill?, openOnly?, objective? }) — the wrong ideas to attack in review.
larry.review.due({ limit?, objective? }) — due subskills, most overdue first. Re-test them unannounced.
larry.plan.get(objective?) — nodes, the current node, dependency order, mermaid.
larry.plan.edit(ops, objective?) — ops are add_node, remove_node, add_edge, remove_edge, reorder; validated before writing, and a cycle is refused with the op that breaks it.
larry.problems.list({ subskill?, objective?, limit? }) — problems set, solutions hidden.
larry.problems.get(id, opts?) — one problem; `solution` is absent until it is concluded.
larry.problems.add({ statement, solution, subskill?, id? }, opts?) — commits the worked solution before the learner sees the statement.
larry.graph.add({ propositions?, chains? }) — one batch into the subject's knowledge graph, tagged with subskill ids.
larry.graph.query({ subskill, limit? }) — the propositions filed under a subskill and the chains that end in one.
larry.lesson.draft({ title, taught, evidence?, misconceptions?, next?, date?, slug? }) — a pure lesson-record draft, whose fields are exactly learn_lesson_save's arguments.
larry.kb.search(query, { k?, subskill? }) — passages from the sources, best first. Empty means no corpus or no match.
larry.kb.anchors(subskill, { k? }) — the passages that ground one subskill.";

/// The arguments of `learn_code`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// The TypeScript to run, as a program body: top-level `await` and `return` are allowed.
    script: String,
    /// One line on what the script is for, echoed in the result so a replay reads as a story.
    #[serde(default)]
    intent: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_code";
}

/// The arguments of `learn_code_help`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct HelpArgs {
    /// `types`, `api`, or a namespace: skillmap, evidence, review, plan, problems, graph, lesson,
    /// kb (`context()` is in `api`). Omit for the whole file.
    #[serde(default)]
    section: Option<String>,
}

impl Arguments for HelpArgs {
    const TOOL: &'static str = "learn_code_help";
}

fn schema() -> Value {
    super::schema_of::<Args>()
}

fn help_schema() -> Value {
    super::schema_of::<HelpArgs>()
}

/// The one `CodeMode` this process runs scripts with: the sandbox and its registry are stateless
/// between runs, so one is enough, and a `OnceLock` keeps every call off a lock.
///
/// The knowledge base is bound here, not by the script's host: `larry.kb.search` reads the subject's
/// textbook index through the same [`crate::source::Sources`] cache the `learn_source_*` tools use,
/// and a subject with nothing indexed returns `[]` with `NO_KB_NOTE` on `larry.context()` rather than
/// pretending it searched (CODEMODE.md §11).
pub fn mode() -> &'static CodeMode {
    static MODE: OnceLock<CodeMode> = OnceLock::new();
    MODE.get_or_init(|| {
        CodeMode::with_kb(Arc::new(crate::source::KbSource::new(crate::source::sources())))
    })
}

/// The code-mode setting the subject's course profile names, `alongside` when it names none.
pub fn setting(subject_dir: &Path) -> ProfileCodeMode {
    let Ok(subject) = Subject::open(subject_dir) else {
        return ProfileCodeMode::Alongside;
    };
    subject
        .course()
        .map(|course| course.profile.code_mode)
        .unwrap_or_default()
}

/// Whether `name` belongs in `tools/list` under `setting`.
///
/// A hidden tool stays callable: `only` is an interface choice for providers with too many tools, and
/// `off` must not break an agent that already learned the names, so `get_tool` and `call` keep the
/// whole table (CODEMODE.md §11.5).
pub fn visible(name: &str, setting: ProfileCodeMode) -> bool {
    match setting {
        ProfileCodeMode::Alongside => true,
        ProfileCodeMode::Off => !CODE_TOOLS.contains(&name),
        ProfileCodeMode::Only => !MOVED_BEHIND_CODE.contains(&name),
    }
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    if args.script.trim().is_empty() {
        return Err(Error::new(
            "learn_code: `script` must not be empty; write the TypeScript that reads what you need \
             and returns it (learn_code_help() has the API)",
        ));
    }
    let subject = ctx.subject()?;
    let report = mode().run_in(subject.dir(), ctx.session_objective(), &args.script, DEFAULT_BUDGET);
    let mut body = report.to_json();
    if let Some(intent) = args.intent.as_deref().map(str::trim).filter(|line| !line.is_empty())
        && let Some(fields) = body.as_object_mut()
    {
        fields.insert("intent".to_owned(), json!(intent));
    }
    Ok(Reply::json(body))
}

fn help(_ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = HelpArgs::parse(arguments)?;
    let dts = mode().dts();
    let sections = sections(&dts);
    let wanted = args.section.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let text = match wanted {
        None => dts.clone(),
        Some(section) => section_text(&dts, section).ok_or_else(|| {
            Error::new(format!(
                "learn_code_help: no section `{section}`; the sections are {}",
                sections.join(", ")
            ))
        })?,
    };
    Ok(Reply::text(
        text.clone(),
        json!({
            "section": wanted,
            "sections": sections,
            "text": text,
            "bytes": text.len(),
            "lines": text.lines().count(),
            "fullBytes": dts.len(),
        }),
    ))
}

/// The section names the generated file has: the types, the API object, and one per namespace.
fn sections(dts: &str) -> Vec<String> {
    let mut names = vec!["types".to_owned(), "api".to_owned()];
    if let Some(api) = api_block(dts) {
        for line in api.lines() {
            let trimmed = line.trim();
            if let Some(name) = trimmed.strip_suffix(": {") {
                let name = name.trim();
                if !name.is_empty() && !name.contains(' ') {
                    names.push(name.to_owned());
                }
            }
        }
    }
    names
}

/// The text of one section, or `None` when the file has no such section.
fn section_text(dts: &str, section: &str) -> Option<String> {
    match section {
        "types" => {
            let end = dts.find("/** The API a code-mode script runs against. */")?;
            Some(dts[..end].to_owned())
        }
        "api" => api_block(dts).map(str::to_owned),
        name => {
            let api = api_block(dts)?;
            let start = api.lines().position(|line| line.trim() == format!("{name}: {{"))?;
            let mut out = String::new();
            let mut depth = 0usize;
            for line in api.lines().skip(start) {
                out.push_str(line);
                out.push('\n');
                depth += line.matches('{').count();
                depth = depth.saturating_sub(line.matches('}').count());
                if depth == 0 {
                    break;
                }
            }
            Some(format!(
                "// larry.{name} — the same doc comments as larry.d.ts; learn_code_help(\"types\") has the types\n{out}"
            ))
        }
    }
}

/// The `declare const larry: { … };` block: every signature, without the named types.
fn api_block(dts: &str) -> Option<&str> {
    let start = dts.find("declare const larry: {")?;
    let tail = &dts[start..];
    let end = tail.find("\n};")?;
    Some(&tail[..end + 3])
}

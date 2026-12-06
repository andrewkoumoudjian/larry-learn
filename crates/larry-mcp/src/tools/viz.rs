//! `learn_viz_check`: the gate between a visual the tutor wrote and a visual the learner sees
//! (`docs/larry/VIZ.md` §1, §5).
//!
//! Three jobs, in the order the doctrine needs them.
//!
//! 1. **The API on demand.** Called with no `source` it returns the generated `larry-viz` skill —
//!    `larry_pedagogy::viz_skill()`, whose node and prop tables are rendered from
//!    `opencode-plugin-spec`'s `contract.json` — so the API reference costs the preamble nothing and
//!    is there the first time the tutor writes a visual.
//! 2. **The check.** `opencode_plugin_runtime::inline::check(source, CheckOpts)` compiles the module
//!    headless, renders it once in both themes through the same PsychoScript host the app's plugins
//!    run on, enforces §4's budget and comes back with `ok` or errors carrying line numbers.
//! 3. **The guard.** While a `learn_ask` question is open, a visual must not show its answer
//!    (SOCRATIC.md §3.4). The tool is given the question id and the examiner's guard text, finds the
//!    question in this server's record, and reports a leak when the source's quoted strings repeat
//!    the committed answer, the rubric, a correct option or a phrase the guard quotes.
//!
//! `save_as` writes the module through the subject's own path
//! (`<subject>/artifacts/viz/<name>.js`), never a path the model made up, and only once the check
//! passes: a broken visual in the subject is worse than none.

use std::path::PathBuf;

use larry_library::ask::Question;
use larry_library::paths::{safe_id, write_atomic_str};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

/// VIZ.md §4: source at most 12 KB.
pub const MAX_SOURCE_BYTES: usize = 12 * 1024;

/// How many words in a row a quoted string must share with the committed answer to count as the same
/// sentence. Two verbatim six-word runs in a figure's label is a restatement, not a coincidence.
const LEAK_WORDS: usize = 6;

pub const TOOL: Tool = Tool {
    name: "learn_viz_check",
    title: "Check a visual",
    description: "Compile-check a ```viz visual before you send it, and load Larry's `larry-viz` skill. \
                  Called with no `source` it returns the skill: the module shape (`module.exports.render = (view) => ...`), \
                  the `canvas`, `plot` and `slider` nodes with the props the host decodes, `ui.now()`, the tone words \
                  (`ink`, `weak`, `accent`, `success`, `warning`, `danger`, `grid` — never `hex()`), the budget, the \
                  predict-then-draw rule, three exemplars. Read it before the first visual of a session. \
                  With a `source` it compiles the CommonJS module headless, renders it in both themes, enforces the budget \
                  (12 KB, 400 nodes, 4 sliders, 3 canvases or plots, 512 samples per `fn` series) and returns `ok` or exact \
                  errors with line numbers: fix them and check again, never send an unchecked visual. \
                  Pass `open_question_id` (the `learn_ask` id) while a question is open and the check reports a leak when \
                  the visual's labels quote its committed answer or rubric — a figure that answers the question spends it. \
                  `save_as: \"eigen-2x2\"` also writes `<subject>/artifacts/viz/eigen-2x2.js`, re-usable later by a \
                  ```viz fence with an empty body and that name; it is written only when the check passes.",
    schema,
    run,
    read_only: false,
};

fn schema() -> Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// The whole CommonJS module: `module.exports.render = (view) => ...`. Omit it to get the
    /// `larry-viz` skill instead.
    #[serde(default)]
    source: String,
    /// Keep the module as `<subject>/artifacts/viz/<name>.js`. A name, not a path.
    #[serde(default)]
    save_as: Option<String>,
    /// The `learn_ask` question id that is still open, so the check can warn when the visual answers it.
    #[serde(default)]
    open_question_id: Option<String>,
    /// The examiner's guard text for that question: what the visual must not give away. Phrases in
    /// quotes are checked against the source as well.
    #[serde(default)]
    guard: Option<String>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_viz_check";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;

    // No source: the skill, which is how the API reaches the tutor without spending the preamble.
    if args.source.trim().is_empty() {
        return Ok(skill_reply(&args));
    }

    let bytes = args.source.len();
    if bytes > MAX_SOURCE_BYTES {
        return Err(Error::new(format!(
            "learn_viz_check: the source is {bytes} bytes; the budget is {MAX_SOURCE_BYTES} (VIZ.md §4). Split it into two \
             visuals or drop the decoration — over budget is an error, never a truncation"
        )));
    }

    let compiled = check(&args.source)?;
    let open = guard(ctx, &args)?;
    let saved = match (&args.save_as, compiled.ok) {
        (Some(name), true) => Some(save(ctx, name, &args.source)?),
        _ => None,
    };

    let warnings = open.warnings.clone();

    let mut next = Vec::new();
    if !compiled.ok {
        next.push("fix every error and call learn_viz_check again; do not send a visual that has not passed");
    } else {
        if open.open {
            next.push(
                "the question is still open: send this only if it shows the situation and not the answer — the learner \
                 predicts first, and explains what they saw after",
            );
        }
        if saved.is_none() && args.save_as.is_some() {
            next.push("nothing was saved: the module has to pass first");
        }
        next.push("send it as a ```viz fence; then ask what they saw (move: explain_why)");
    }

    let ok = compiled.ok && open.leaks.is_empty();
    let counts = compiled.counts;
    let structured = json!({
        "ok": ok,
        "compiled": compiled.ok,
        "summary": compiled.summary,
        "errors": compiled.errors,
        "warnings": warnings,
        "budget": {
            "source_bytes": bytes,
            "max_source_bytes": MAX_SOURCE_BYTES,
            "nodes": counts.nodes,
            "sliders": counts.sliders,
            "figures": counts.figures,
        },
        "saved_to": saved.as_ref().map(|path| path.display().to_string()),
        "reuse_as": saved.and_then(|_| args.save_as.as_ref().map(|name| fence_name(name))),
        "open_question": open.question_id.map(|id| json!({
            "question_id": id,
            "still_open": open.open,
            "leaks": open.leaks,
        })),
        "next": next.join("; "),
    });
    Ok(Reply::json(structured))
}

/// The skill, as the tool returns it when no source is given.
fn skill_reply(args: &Args) -> Reply {
    let skill = larry_pedagogy::viz_skill();
    let text = format!(
        "{}\n\n---\n\nSend a visual as a ```` ```viz ```` fence holding one CommonJS module, then check it with \
         `learn_viz_check {{ source }}` before sending.{}",
        skill.trim_end(),
        if args.save_as.is_some() { " `save_as` needs a `source` to save." } else { "" }
    );
    Reply::text(
        text,
        json!({
            "ok": true,
            "skill": larry_pedagogy::VIZ_SKILL_NAME,
            "bytes": skill.len(),
            "next": "write the module against this, then call learn_viz_check with it before sending",
        }),
    )
}

/// The compiler's verdict, as this tool reports it.
struct Checked {
    ok: bool,
    errors: Vec<String>,
    /// `ok: N bytes, N nodes, …`, or the errors: the line the tutor reads first.
    summary: String,
    /// What the last render built, from the compiler's own budget counters.
    counts: opencode_plugin_runtime::inline::Counts,
}

/// `opencode_plugin_runtime::inline::check(source, CheckOpts)`: the module compiles and renders once
/// in each theme headless, on the same PsychoScript host the app's plugins run on
/// (`docs/larry/VIZ.md` §1, §3).
fn check(source: &str) -> Result<Checked> {
    let report = opencode_plugin_runtime::inline::check(source, Default::default());
    Ok(Checked {
        ok: report.ok,
        errors: report.errors.iter().map(ToString::to_string).collect(),
        summary: report.message(),
        counts: report.counts,
    })
}

/// The open-question guard: whether the question is still open, and what the visual would give away.
struct Guarded {
    question_id: Option<String>,
    open: bool,
    leaks: Vec<String>,
    warnings: Vec<String>,
}

fn guard(ctx: &Ctx, args: &Args) -> Result<Guarded> {
    let Some(id) = args.open_question_id.as_deref().map(str::trim).filter(|id| !id.is_empty()) else {
        if args.guard.is_some() {
            return Ok(Guarded {
                question_id: None,
                open: false,
                leaks: Vec::new(),
                warnings: vec![
                    "`guard` was given without `open_question_id`: nothing to check it against, so the leak scan did not \
                     run"
                        .to_owned(),
                ],
            });
        }
        return Ok(Guarded { question_id: None, open: false, leaks: Vec::new(), warnings: Vec::new() });
    };

    let Some(record) = ctx.recalled(id) else {
        return Ok(Guarded {
            question_id: Some(id.to_owned()),
            open: false,
            leaks: Vec::new(),
            warnings: vec![format!(
                "question `{id}` is not in this process's record (it was asked in another session, or the server \
                 restarted): the visual was not checked against its answer"
            )],
        });
    };
    let objective_slug = record.objective;
    let question = record.question;

    let open = still_open(ctx, &objective_slug, id)?;
    let mut leaks = Vec::new();
    if open {
        leaks = leaks_into(&sensitive(&question, args.guard.as_deref()), &args.source);
    }

    Ok(Guarded {
        question_id: Some(id.to_owned()),
        open,
        warnings: if open && leaks.is_empty() {
            vec![format!(
                "question `{id}` is still open: no label in this source quotes its committed answer, rubric or a correct \
                 option — read it once more before sending, since only quoted text can be checked"
            )]
        } else {
            Vec::new()
        },
        leaks,
    })
}

/// Whether `question_id` has no recorded attempt yet: asked, ungraded, and therefore still owed.
fn still_open(ctx: &Ctx, objective_slug: &str, question_id: &str) -> Result<bool> {
    let subject = ctx.subject()?;
    let objective = subject.objective(objective_slug).map_err(|e| Error::tool("learn_viz_check", e))?;
    let map = objective.skill_map().map_err(|e| Error::tool("learn_viz_check", e))?;
    let graded = map
        .subskills
        .iter()
        .flat_map(|subskill| subskill.evidence.iter())
        .any(|entry| entry.question_id.as_deref() == Some(question_id) && entry.result.is_some());
    Ok(!graded)
}

/// Everything the learner must not see before they answer: the committed answer, the rubric, the
/// correct options, and whatever the guard puts in quotes.
fn sensitive(question: &Question, guard: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(answer) = &question.reference_answer {
        out.push(answer.clone());
    }
    if let Some(rubric) = &question.rubric {
        out.push(rubric.clone());
    }
    for option in &question.options {
        if question.correct.contains(&option.id) {
            out.push(option.text.clone());
        }
    }
    if let Some(guard) = guard {
        out.extend(quoted(guard));
    }
    out.retain(|text| words(text).len() >= 2);
    out
}

/// Quoted strings in `source` that repeat a sensitive phrase: the leak, with the words that matched.
/// Short committed answers (2–5 words) are matched whole; longer answers use `LEAK_WORDS`-word windows.
fn leaks_into(sensitive: &[String], source: &str) -> Vec<String> {
    let mut windows: Vec<String> = Vec::new();
    for text in sensitive {
        let w = words(text);
        if w.len() < 2 {
            continue;
        }
        let span = w.len().min(LEAK_WORDS);
        for window in w.windows(span) {
            windows.push(window.join(" "));
        }
    }
    if windows.is_empty() {
        return Vec::new();
    }

    let mut leaks: Vec<String> = Vec::new();
    let written = words(source).join(" ");
    for window in windows {
        if !written.contains(&window) {
            continue;
        }
        let phrase: String = window.split(' ').take(8).collect::<Vec<_>>().join(" ");
        let note = format!(
            "the source repeats \"{phrase}…\", which is part of the answer committed for that question: the figure would \
             answer it"
        );
        if !leaks.contains(&note) {
            leaks.push(note);
        }
    }
    leaks
}

/// The words of a text, lowercased, with everything that is not a letter or digit dropped: the unit
/// the leak scan compares, so punctuation, casing and line wrapping cannot hide a repetition.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The parts of `text` inside `"…"`, `'…'` or `` `…` ``.
fn quoted(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in text.chars() {
        match quote {
            Some(open) => {
                if escaped {
                    current.push(ch);
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == open {
                    out.push(std::mem::take(&mut current));
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' || ch == '`' {
                    quote = Some(ch);
                    current.clear();
                }
            }
        }
    }
    out
}

/// Writes the module to `<subject>/artifacts/viz/<name>.js` and returns the path.
fn save(ctx: &Ctx, name: &str, source: &str) -> Result<PathBuf> {
    let subject = ctx.subject()?;
    let stem = fence_name(name);
    if stem.is_empty() {
        return Err(Error::new("learn_viz_check: `save_as` needs a name, not a path (e.g. \"eigen-2x2\")"));
    }
    let path: PathBuf = subject.dir().join("artifacts").join("viz").join(format!("{stem}.js"));
    write_atomic_str(&path, source.trim_end()).map_err(|e| Error::tool("learn_viz_check", e))?;
    Ok(path)
}

/// A `save_as` value as the file stem and the fence name both use it: the last path segment, without
/// `.js`, made safe for the subject directory.
fn fence_name(name: &str) -> String {
    let name = name.trim();
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = name.strip_suffix(".js").unwrap_or(name);
    safe_id(name)
}

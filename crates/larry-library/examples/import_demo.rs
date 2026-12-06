//! Importing an existing learner's record, end to end, against samples built from the references.
//!
//! ```text
//! TMPDIR=$PWD/target/tmp cargo run -p larry-library --example import_demo
//! TMPDIR=$PWD/target/tmp cargo run -p larry-library --example import_demo -- <folder> [<folder>…]
//! ```
//!
//! With no arguments it builds samples under `target/tmp/import-sample` — a LearnHarness `data`
//! folder (field by field the shape of `tests/fixtures/golden-data` in that checkout) and two
//! codex-learn workspaces (the `curriculum-files.md` templates filled in beside the
//! `learner-profile.md` and `lessons/<subject>/` records, one workspace holding two curricula) —
//! imports each into a subject of the scratch library at `target/tmp/import-lib`, prints the
//! reports, and reads every subject back through the library's own API, which is the app's read
//! path. It then imports the same folders again, to show a second run writes nothing twice.
//!
//! With arguments it imports each folder named — a real LearnHarness `data` folder, a folder above
//! one, or a codex-learn workspace — into a subject of its own, so the importer can be pointed at a
//! genuine record and its report read line by line.
//!
//! Nothing here is a test: it is the levers a person turns by hand, printing what happened.

use std::path::{Path, PathBuf};

use larry_library::import::{self, Source};
use larry_library::{Library, Objective, Subject};

fn main() -> Result<(), String> {
    let tmp = workspace_root().join("target").join("tmp");
    let samples = tmp.join("import-sample");
    let library_root = tmp.join("import-lib");
    // The scratch library starts empty every run; the samples are only rebuilt when this run makes
    // them, so a run against a folder of real records leaves the samples (and its own folders) alone.
    if library_root.exists() {
        std::fs::remove_dir_all(&library_root).map_err(|error| format!("{}: {error}", library_root.display()))?;
    }
    let mut library = Library::open(&library_root).map_err(|error| format!("library: {error}"))?;
    println!("library: {}", library_root.display());

    let named: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if named.is_empty() {
        if samples.exists() {
            std::fs::remove_dir_all(&samples).map_err(|error| format!("{}: {error}", samples.display()))?;
        }
        create_dir(&samples)?;
        samples_end_to_end(&mut library, &samples)
    } else {
        for path in &named {
            real_folder(&mut library, path)?;
        }
        Ok(())
    }
}

/// The built-in run: both samples, both read back, then both imported a second time.
fn samples_end_to_end(library: &mut Library, samples: &Path) -> Result<(), String> {
    let harness = learnharness_sample(&samples.join("learnharness"))?;
    let codex = codex_learn_sample(samples)?;
    println!(
        "detect: the LearnHarness folder is {}, the codex-learn workspace is {}",
        label(import::detect(&harness)),
        label(import::detect(&codex))
    );

    let first = library
        .create_subject("Bayesian knowledge tracing")
        .map_err(|error| format!("create subject: {error}"))?;
    run(library, first.slug(), &harness)?;
    show(library, first.slug())?;

    let second = library
        .create_subject("Rust ownership")
        .map_err(|error| format!("create subject: {error}"))?;
    run(library, second.slug(), &codex)?;
    show(library, second.slug())?;

    // A workspace with two curricula is a question, not a guess: nothing is written, and the report
    // names both folders and asks for the one to import.
    println!("\n== a workspace holding two curricula ==");
    run(library, second.slug(), &samples.join("codex-learn-two"))?;

    // The same folder, this time the one that was picked: the workspace's own lessons and profile
    // still come with it, because a `curricula/<subject>` folder belongs to the workspace above it.
    println!("\n== the curriculum folder picked out of a workspace ==");
    run(library, second.slug(), &samples.join("codex-learn").join("curricula").join("rust"))?;

    println!("\n== a second run writes nothing twice ==");
    run(library, first.slug(), &harness)?;
    run(library, second.slug(), &codex)?;
    show(library, first.slug())?;
    show(library, second.slug())?;

    let nowhere = samples.join("not-a-record");
    create_dir(&nowhere)?;
    println!(
        "\nnothing at a plain folder detects as a record: {}",
        label(import::detect(&nowhere))
    );
    if let Err(error) = import::import(library, second.slug(), &nowhere) {
        println!("and importing it is refused: {error}");
    }
    Ok(())
}

/// One folder named on the command line: a fresh subject, the import, the report, the read-back.
fn real_folder(library: &mut Library, path: &Path) -> Result<(), String> {
    let source = import::detect(path);
    println!("\n== {} detects as {} ==", path.display(), label(source));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("imported")
        .to_owned();
    if source.is_none() {
        println!("it is neither a LearnHarness data folder nor a codex-learn workspace, so it is not imported");
        return Ok(());
    }
    let subject = library
        .create_subject(&name)
        .map_err(|error| format!("create subject: {error}"))?;
    run(library, subject.slug(), path)?;
    show(library, subject.slug())
}

/// Import one folder into one subject, printing the report.
fn run(library: &Library, slug: &str, path: &Path) -> Result<(), String> {
    println!("\n== import {} ==", path.display());
    let report = import::import(library, slug, path).map_err(|error| format!("import: {error}"))?;
    print!("{report}");
    Ok(())
}

/// Read the subject back through the library's own readers: the objective, its levels and their
/// evidence, its plan, its lessons, its problems, the graph, and the curriculum tables.
fn show(library: &Library, slug: &str) -> Result<(), String> {
    let subject = library.subject(slug).map_err(|error| format!("subject: {error}"))?;
    let curriculum = subject.curriculum().map_err(|error| format!("curriculum: {error}"))?;
    println!("\n-- {slug} --");
    println!("title: {}", subject.title());
    let objective = active(&subject);
    println!(
        "objective: {}",
        objective.as_ref().map(|objective| format!("`{}` “{}”", objective.slug(), objective.title())).unwrap_or_else(|| "none".to_owned())
    );
    if let Some(objective) = &objective {
        let map = objective.skill_map().map_err(|error| format!("skill map: {error}"))?;
        println!(
            "skill map `{}`, {} subskills, target {}, phase {:?}",
            map.topic,
            map.subskills.len(),
            map.target_level,
            objective.meta().phase
        );
        for subskill in &map.subskills {
            let sources: Vec<&str> = subskill.evidence.iter().filter_map(|entry| entry.source.as_deref()).collect();
            // The doctrine check: an imported entry is never a countable pass, so the count below
            // is what could earn a raise, and right after an import it is zero everywhere.
            let countable = subskill.evidence.iter().filter(|entry| entry.is_countable_pass()).count();
            println!(
                "  {:<44} level {}  evidence {}  passes {}  {}  next review {}",
                subskill.name,
                subskill.level,
                subskill.evidence.len(),
                countable,
                if sources.is_empty() { "no source".to_owned() } else { origin(&sources) },
                subskill.next_review.as_deref().unwrap_or("—")
            );
            if let Some(first) = subskill.evidence.first()
                && let Some(note) = &first.note
            {
                println!("    {} [{}] {}", first.at, first.kind.as_str(), note.chars().take(110).collect::<String>());
            }
        }
        let plan = objective.plan().map_err(|error| format!("plan: {error}"))?;
        if !plan.is_empty() {
            println!("plan:");
            for node in &plan.nodes {
                println!("  {:<40} {:<8} after {:?}", node.label, node.state.as_str(), node.deps);
            }
        }
        let lessons = objective.lessons().map_err(|error| format!("lessons: {error}"))?;
        println!("lesson records: {}", lessons.len());
        for lesson in &lessons {
            println!("  lessons/{} — {}", lesson.file_name(), lesson.title);
        }
        let problems = objective.problems().map_err(|error| format!("problems: {error}"))?;
        if !problems.is_empty() {
            println!("practice problems: {}", problems.len());
            for problem in &problems {
                println!("  {} — {} — {}", problem.id, problem.outcome.as_str(), problem.statement.chars().take(70).collect::<String>());
            }
        }
    }
    let graph = subject.graph().map_err(|error| format!("graph: {error}"))?;
    println!(
        "graph: {} propositions, {} chains, {} unreadable lines",
        graph.propositions.len(),
        graph.chains.len(),
        graph.skipped
    );
    for proposition in graph.propositions.iter().take(2) {
        println!("  {} {:?}", proposition.id, proposition.text.chars().take(80).collect::<String>());
    }
    for chain in graph.chains.iter().take(1) {
        println!("  {} {:?} → {}", chain.id, chain.premises, chain.conclusion);
    }
    println!(
        "curriculum: {} units, {} concept rows, {} placement rows",
        curriculum.map_rows.len(),
        curriculum.concept_rows.len(),
        curriculum.placement_rows.len()
    );
    for row in &curriculum.concept_rows {
        println!("  {:<34} {:<16} {}", row.concept, row.status, row.next_action);
    }
    let note = curriculum.progress.lines().position(|line| line.contains("Imported mastery is unverified"));
    println!(
        "progress.md: {} lines, the unverified note is {}",
        curriculum.progress.lines().count(),
        match note {
            Some(at) => format!("at line {}", at + 1),
            None => "absent".to_owned(),
        }
    );
    println!("learner-notes.md: {} lines", curriculum.learner_notes.lines().count());
    let profile = library.learner_profile().map_err(|error| format!("learner profile: {error}"))?;
    println!("library learner-profile.md: {} lines", profile.lines().count());
    Ok(())
}

/// The subject's active objective, or the first one it has.
fn active(subject: &Subject) -> Option<Objective> {
    subject.active_objective().or_else(|| subject.objectives().ok()?.into_iter().next())
}

/// The distinct origins the evidence carries, for the printout.
fn origin(sources: &[&str]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for source in sources {
        if !seen.contains(source) {
            seen.push(source);
        }
    }
    seen.join(", ")
}

fn workspace_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    match manifest.parent().and_then(Path::parent) {
        Some(root) => root.to_path_buf(),
        None => manifest.to_path_buf(),
    }
}

/// A detected source's name, or `nothing`.
fn label(source: Option<Source>) -> String {
    source.map_or_else(|| "nothing".to_owned(), |source| source.label().to_owned())
}

fn create_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        create_dir(parent)?;
    }
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// A LearnHarness `data` folder: two sessions and the graph ledgers beside them.
///
/// Every shape here is the one `tests/fixtures/golden-data` in the LearnHarness checkout holds,
/// read through its own `skills/learnharness/references/data-format.md`: an unstamped chat record
/// (`version` absent means 1) whose messages carry `id`, `role` and a millisecond `timestamp`;
/// assistant turns holding `{type: "toolCall", id, name, arguments}` blocks, results joined to them
/// by `toolCallId` with the answer in `details`; `details.kind` one of `quiz`, `ask` or `explain`
/// and `confidence` the learner's 0–100 self-report; `custom` markers around the practice
/// lifecycle; and a `conclude` whose `outcome` is one of `solved`, `solvedWithHints`, `movedOn`,
/// `surrendered` (`src/agent/tools/practice.ts`) or the synthesized `dismissed`.
fn learnharness_sample(dir: &Path) -> Result<PathBuf, String> {
    let data = dir.join("data");
    write(&data.join("graph").join("format.json"), "{\n\t\"version\": 1\n}\n")?;
    write(&data.join("chats").join("chat_demo_bkt.json"), CHAT_TEACH)?;
    write(&data.join("chats").join("chat_demo_practice.json"), CHAT_PRACTICE)?;
    write(&data.join("graph").join("nodes.jsonl"), NODES)?;
    write(&data.join("graph").join("chains.jsonl"), CHAINS)?;
    Ok(data)
}

/// A teaching session: a probe and a quiz the learner answered, one they dismissed, an `explain`
/// in their own words, and a practice problem concluded `solved`.
const CHAT_TEACH: &str = r#"{
	"id": "chat_demo_bkt",
	"title": "Bayesian knowledge tracing",
	"createdAt": "2026-10-08T16:17:12.842Z",
	"updatedAt": "2026-10-08T17:02:03.001Z",
	"settings": { "thinkingLevel": "medium" },
	"messages": [
		{ "id": "msg_1", "role": "user", "timestamp": 1791475800000, "content": "teach me BKT" },
		{
			"id": "msg_2",
			"role": "assistant",
			"timestamp": 1791476340000,
			"api": "anthropic",
			"provider": "anthropic",
			"model": "claude-sonnet-5-5",
			"usage": { "input": 4102, "output": 230 },
			"content": [
				{ "type": "text", "text": "Before I explain: in the standard BKT model, what happens to mastery between items?" },
				{
					"type": "toolCall",
					"id": "call_demo_q1",
					"name": "probe",
					"arguments": {
						"question": "In the standard BKT model, what is assumed about forgetting?",
						"options": [ { "label": "Forgetting is modelled symmetrically." }, { "label": "Mastery is absorbing between items." } ],
						"correctAnswer": "absorbing",
						"details": "The learning transition applies only to the unmastered state.",
						"explanation": "Nothing can be un-learned between items."
					}
				}
			]
		},
		{
			"id": "msg_3",
			"role": "toolResult",
			"timestamp": 1791476520000,
			"isError": false,
			"toolCallId": "call_demo_q1",
			"toolName": "probe",
			"content": "Answered: 2",
			"details": {
				"kind": "quiz",
				"tool": "probe",
				"questionType": "predict",
				"questionText": "In the standard BKT model, what is assumed about forgetting?",
				"options": [ { "index": 1, "label": "Forgetting is modelled symmetrically." }, { "index": 2, "label": "Mastery is absorbing between items." } ],
				"dontKnow": false,
				"answers": [ { "label": "Mastery is absorbing between items.", "value": "absorbing", "index": 2 } ],
				"thinking": "Mastery is absorbing: there is no forget transition.",
				"answeredAt": "2026-10-08T16:20:00.000Z",
				"correctIndices": [ 2 ],
				"correct": true,
				"confidence": 80
			}
		},
		{
			"id": "msg_4",
			"role": "assistant",
			"timestamp": 1791476700000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_q2",
					"name": "quiz",
					"arguments": {
						"question": "With S = 0.1, G = 0.3 and p- = 0.44, what is the belief after a correct answer?",
						"options": [ { "label": "0.70" }, { "label": "0.44" } ],
						"correctAnswer": "0.70",
						"type": "check",
						"nodeId": "n_demo_absorbing"
					}
				}
			]
		},
		{
			"id": "msg_5",
			"role": "toolResult",
			"timestamp": 1791477060000,
			"isError": false,
			"toolCallId": "call_demo_q2",
			"toolName": "quiz",
			"content": "Dismissed",
			"details": {
				"kind": "quiz",
				"questionType": "check",
				"questionText": "With S = 0.1, G = 0.3 and p- = 0.44, what is the belief after a correct answer?",
				"dontKnow": false,
				"dismissed": true,
				"answeredAt": "2026-10-08T16:31:00.000Z"
			}
		},
		{
			"id": "msg_6",
			"role": "assistant",
			"timestamp": 1791477480000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_ask",
					"name": "ask_user_question",
					"arguments": {
						"question": "Which part should we take next?",
						"options": [ { "label": "The belief update" }, { "label": "The parameters" } ],
						"details": "A goal question, not a check."
					}
				}
			]
		},
		{
			"id": "msg_7",
			"role": "toolResult",
			"timestamp": 1791477600000,
			"isError": false,
			"toolCallId": "call_demo_ask",
			"toolName": "ask_user_question",
			"content": "Other: the belief update",
			"details": {
				"kind": "ask",
				"tool": "ask_user_question",
				"questionText": "Which part should we take next?",
				"options": [ { "index": 1, "label": "The belief update" }, { "index": 2, "label": "The parameters" } ],
				"dontKnow": false,
				"other": "The belief update, because that is where I get lost.",
				"answeredAt": "2026-10-08T16:34:00.000Z"
			}
		},
		{
			"id": "msg_8",
			"role": "assistant",
			"timestamp": 1791477480000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_r1",
					"name": "recall",
					"arguments": {
						"question": "How is the belief updated after each response?",
						"correctAnswer": "By Bayes' rule, with a predict step before it.",
						"type": "check",
						"nodeId": "n_demo_hidden"
					}
				}
			]
		},
		{
			"id": "msg_9",
			"role": "toolResult",
			"timestamp": 1791478200000,
			"isError": false,
			"toolCallId": "call_demo_r1",
			"toolName": "recall",
			"content": "Free response recorded",
			"details": {
				"kind": "explain",
				"tool": "recall",
				"questionText": "How is the belief updated after each response?",
				"options": [],
				"dontKnow": false,
				"answers": [],
				"answeredAt": "2026-10-08T16:40:00.000Z",
				"text": "Bayes' rule, conditioning on the response.",
				"committed": "Advance the belief by the learn rate, then condition on the response."
			}
		},
		{
			"id": "msg_10",
			"role": "assistant",
			"timestamp": 1791478660000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_p1",
					"name": "problem",
					"arguments": {
						"statement": "Name the three load-bearing features of knowledge tracing, and say what collapses without each.",
						"mode": "explain",
						"modelSolution": "A hidden state, only indirect noisy observations of it, and the state moving over time.",
						"target": [ "n_demo_hidden" ]
					}
				}
			]
		},
		{
			"id": "msg_11",
			"role": "toolResult",
			"timestamp": 1791478700000,
			"isError": false,
			"toolCallId": "call_demo_p1",
			"toolName": "problem",
			"content": "Problem posed",
			"details": null
		},
		{ "id": "msg_12", "role": "custom", "customType": "practice-thinking", "timestamp": 1791478800000, "details": { "problemCallId": "call_demo_p1", "text": "hidden, noisy, moving" } },
		{
			"id": "msg_13",
			"role": "assistant",
			"timestamp": 1791478860000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_c1",
					"name": "conclude",
					"arguments": { "outcome": "solved", "verdict": "All three named, and each mapped to the right collapse." }
				}
			]
		},
		{
			"id": "msg_14",
			"role": "toolResult",
			"timestamp": 1791478870000,
			"isError": false,
			"toolCallId": "call_demo_c1",
			"toolName": "conclude",
			"content": "Concluded",
			"details": null
		}
	]
}
"#;

/// A practice session: one problem concluded `movedOn`, and one the learner dismissed, which
/// LearnHarness records as a synthesized `conclude` carrying `outcome: "dismissed"`.
const CHAT_PRACTICE: &str = r#"{
	"id": "chat_demo_practice",
	"title": "Practice: relational keys",
	"kind": "practice",
	"createdAt": "2026-10-09T09:00:00.000Z",
	"updatedAt": "2026-10-09T09:30:00.000Z",
	"messages": [
		{ "id": "msg_1", "role": "user", "timestamp": 1791536460000, "content": "practice keys" },
		{
			"id": "msg_2",
			"role": "assistant",
			"timestamp": 1791536520000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_p2",
					"name": "problem",
					"arguments": {
						"statement": "Why must a table have a primary key?",
						"mode": "explain",
						"modelSolution": "Rows are unordered and identified only by their values.",
						"target": []
					}
				}
			]
		},
		{
			"id": "msg_3",
			"role": "toolResult",
			"timestamp": 1791536530000,
			"isError": false,
			"toolCallId": "call_demo_p2",
			"toolName": "problem",
			"content": "Problem posed",
			"details": null
		},
		{ "id": "msg_4", "role": "custom", "customType": "practice-thinking", "timestamp": 1791537000000, "details": { "problemCallId": "call_demo_p2", "text": "so two rows are not the same row" } },
		{
			"id": "msg_5",
			"role": "assistant",
			"timestamp": 1791537600000,
			"content": [ { "type": "toolCall", "id": "call_demo_c2", "name": "conclude", "arguments": { "outcome": "movedOn" } } ]
		},
		{ "id": "msg_6", "role": "custom", "customType": "practice-next", "timestamp": 1791537610000, "details": {} },
		{
			"id": "msg_7",
			"role": "assistant",
			"timestamp": 1791538000000,
			"content": [
				{
					"type": "toolCall",
					"id": "call_demo_p3",
					"name": "problem",
					"arguments": { "statement": "Which key does a junction table need?", "mode": "choice", "modelSolution": "A composite key over both sides.", "target": [] }
				}
			]
		},
		{
			"id": "msg_8",
			"role": "toolResult",
			"timestamp": 1791538010000,
			"isError": false,
			"toolCallId": "call_demo_p3",
			"toolName": "problem",
			"content": "Problem posed",
			"details": null
		},
		{ "id": "msg_9", "role": "custom", "customType": "problem-dismissed", "timestamp": 1791538300000, "details": { "problemCallId": "call_demo_p3" } },
		{
			"id": "msg_10",
			"role": "assistant",
			"timestamp": 1791538400000,
			"content": [ { "type": "toolCall", "id": "call_conc_call_demo_p3", "name": "conclude", "arguments": { "outcome": "dismissed" } } ]
		},
		{
			"id": "msg_11",
			"role": "toolResult",
			"timestamp": 1791538410000,
			"isError": false,
			"toolCallId": "call_conc_call_demo_p3",
			"toolName": "conclude",
			"content": "Concluded",
			"details": { "outcome": "dismissed", "problemCallId": "call_demo_p3" }
		}
	]
}
"#;

/// The propositions: 12-hex ids, a short `name` that is a label (not the claim), the `statement`
/// as the assertion, exact-string `aliases`, and `provenance` points at the chat or the imported
/// source that carried them.
const NODES: &str = concat!(
    r#"{"id":"n_demo1a2b3c4d","name":"Hidden state","statement":"The learner's knowledge state is hidden: it cannot be read off directly, only inferred from the learner's responses.","aliases":["Latent knowledge"],"createdAt":"2026-09-30T14:51:12.437Z","provenance":[{"chatId":"chat_demo_bkt","messageId":"msg_2"}]}"#,
    "\n",
    r#"{"id":"n_demo5e6f7a8b","name":"Mastery is absorbing","statement":"In BKT the learning transition applies only to the unmastered state, so a mastered skill cannot regress between items.","aliases":["No forgetting"],"createdAt":"2026-09-30T14:51:12.437Z","provenance":[{"chatId":"chat_demo_bkt","messageId":"msg_3"}]}"#,
    "\n",
    // The same id asserted twice: the first line defines the node, and a later line keeps it out.
    r#"{"id":"n_demo1a2b3c4d","name":"Hidden state (again)","statement":"A second assertion for the same proposition.","aliases":[],"createdAt":"2026-09-30T15:10:00.000Z","provenance":[{"chatId":"chat_demo_bkt","messageId":"msg_9"}]}"#,
    "\n",
    r#"{"id":"n_demo9c0d1e2f","name":"Slip and guess","statement":"Every response is noisy: a slip is a wrong answer when the skill is mastered, a guess a right one when it is not.","aliases":[],"createdAt":"2026-09-30T14:51:12.437Z","provenance":[{"chatId":"src_demo0notes","messageId":""}]}"#,
    "\n",
    "{not json at all\n",
);

/// The chains: premises used together, one conclusion, remapped onto the propositions above. The
/// second names a premise the graph does not hold, so it is reported rather than repaired.
const CHAINS: &str = concat!(
    r#"{"id":"arg_demo0a1b2c","premises":["n_demo1a2b3c4d","n_demo9c0d1e2f"],"conclusion":"n_demo5e6f7a8b","createdAt":"2026-09-30T14:51:12.437Z","provenance":[{"chatId":"chat_demo_bkt","messageId":"msg_9"}]}"#,
    "\n",
    r#"{"id":"arg_demo3d4e5f","premises":["n_demo_missing"],"conclusion":"n_demo5e6f7a8b","createdAt":"2026-09-30T14:51:12.437Z","provenance":[]}"#,
    "\n",
);

/// A codex-learn workspace: the `learner-profile.md` template filled in, one `curricula/<subject>/`
/// folder filled from `curriculum-files.md`, and one dated lesson record beside its index.
fn codex_learn_sample(dir: &Path) -> Result<PathBuf, String> {
    let one = dir.join("codex-learn");
    workspace(&one, &["rust"])?;
    // A second workspace holding two curricula: one subject holds one, so the import has to ask
    // which rather than pick for the learner.
    workspace(&dir.join("codex-learn-two"), &["rust", "algebra"])?;
    Ok(one)
}
/// One workspace: the learner profile, a `curricula/<subject>/` folder per name, and the record of
/// the lessons it holds.
fn workspace(root: &Path, curricula: &[&str]) -> Result<(), String> {
    write(&root.join("learner-profile.md"), LEARNER_PROFILE)?;
    for name in curricula {
        let dir = root.join("curricula").join(name);
        if *name == "rust" {
            write(&dir.join("subject-curriculum.md"), SUBJECT_CURRICULUM)?;
            write(&dir.join("curriculum-map.md"), CURRICULUM_MAP)?;
            write(&dir.join("progress.md"), PROGRESS)?;
            write(&dir.join("learner-notes.md"), LEARNER_NOTES)?;
            let lessons = root.join("lessons").join("rust");
            write(&lessons.join("index.md"), LESSON_INDEX)?;
            write(&lessons.join("2026-11-06-ownership-moves.md"), LESSON)?;
        } else {
            write(&dir.join("progress.md"), OTHER_PROGRESS)?;
        }
    }
    Ok(())
}

/// The `learner-profile.md` template, every `<...>` answered.
const LEARNER_PROFILE: &str = "\
# Learner profile

**Setup status:** COMPLETE

- **Default pace:** one idea at a time, with a worked example before a check
- **Explanation and example preferences:** concrete Rust snippets, no analogies
- **Check style:** short free recall first, then one multiple-choice check
- **Feedback style:** direct, say what was missing
- **Accessibility and energy needs:** none recorded
- **General notes:** prefers evening sessions
";

const SUBJECT_CURRICULUM: &str = "\
# Rust curriculum

## Outcome and scope

Be able to explain and use ownership, moves, borrows and lifetimes in code I write.

## Subject-specific teaching modifiers

Always start from a program that does not compile, and name the compiler's own error.

## Progression and evidence rules

A unit is secure only after a cold re-test a week later.

## Source directive

The Rust Book, chapters 4 and 10, as references only.

## Safety constraints

No unsafe code in examples.
";

const CURRICULUM_MAP: &str = "\
# Rust curriculum map

| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
| Ownership and moves | — | Read a move off a snippet and name the drop point | Finds the invalidating move in a 20-line program |
| Borrows | Ownership and moves | Split a borrow so the mutable one ends first | Fixes an aliasing error without help |
| Lifetimes | Borrows | Explain why a lifetime is needed | Names the lifetime the compiler cannot elide |
";

const PROGRESS: &str = "\
# Rust progress

## Initial placement

| Dependency / concept | Observed evidence | Date | Starting-point implication |
| --- | --- | --- | --- |
| ownership and moves | read a move off a snippet and named the drop point | 2026-11-06 | place moves at 2 |
| borrows | could state the aliasing rule but not apply it | 2026-11-06 | place borrows at 2 |

## Concept evidence

| Concept | Status | Observed evidence | Date | Next action |
| --- | --- | --- | --- | --- |
| Ownership and moves | 4/5 | found the invalidating move in a 20-line program | 2026-11-18 | review at 14 days |
| Borrows | partial | split a borrow so the mutable one ends first | 2026-11-20 | re-test cold |
| Lifetimes | unassessed | not taught yet | 2026-11-20 | first explanation, then a check |
| Drop order | secure | predicted every drop in a four-binding example | 2026-11-21 | re-test after a week with a nested scope |
| Interior mutability | seen it, unsure | none recorded | 2026-11-21 | nothing |
";

const LEARNER_NOTES: &str = "\
# Rust learner notes

## Subject preferences

Prefers the compiler's message first, then the idea behind it.

## Learner-reported needs

Freezes when a lifetime error mentions three lifetimes.

## Route decisions

Borrows before lifetimes; the learner asked for the reverse and then agreed.
";

const LESSON_INDEX: &str = "\
# Rust lesson index

| Date | Lesson | Outcome | Evidence / next frontier | Artifacts |
| --- | --- | --- | --- | --- |
| 2026-11-06 | [Ownership and moves](2026-11-06-ownership-moves.md) | Read a move off a snippet | Recheck drop order | |
";

const LESSON: &str = "\
# Ownership and moves

## Intended outcome

Read a move off a snippet and name where the value is dropped.

## Foundations established

- A move transfers ownership; the old binding cannot be used.
- Drops run at the end of the owning scope, in reverse declaration order.

## What I now understand

- Asking for a value after moving it is asking a variable that no longer owns anything.

## Checks and corrections

- Shown a snippet with a move into a function: named the drop point correctly.
- First attempt called it a copy; the correction was that `String` has no `Copy`.

## Next frontier

- Borrowing, so a function can read a value without taking it.

## Related artifacts

- (none)

## Sources

- The Rust Book, chapter 4.
";

/// A second curriculum folder in the same workspace, to show that one import reads one of them.
const OTHER_PROGRESS: &str = "\
# Algebra progress

## Concept evidence

| Concept | Status | Observed evidence | Date | Next action |
| --- | --- | --- | --- | --- |
| Span | stale | decided a span from three vectors | 2026-09-30 | revisit |
";

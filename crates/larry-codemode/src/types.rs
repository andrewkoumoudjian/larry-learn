//! The named types in `larry.d.ts`, declared once from the same registry as the bindings.
//!
//! Every field here mirrors what the handlers in [`crate::api`] actually return, and every doc line
//! is what the model reads, so the reference and the host cannot drift apart.

use crate::binding::{Field, Interface, Registry, Ty};

/// Declares the API's named types, before the bindings that use them.
pub fn declare(registry: &mut Registry) {
    registry.interface(Interface::alias(
        "LarryPhase",
        "Where the objective stands (SOCRATIC.md §3.1).\n`none` means the subject has no active objective.",
        "\"diagnosing\" | \"learning\" | \"reviewing\" | \"assessing\" | \"mastered\" | \"paused\" | \"none\"",
    ));
    registry.interface(Interface::object(
        "LarrySubject",
        "The subject you are teaching in.",
        vec![
            Field::new("slug", Ty::Str).doc("The directory name."),
            Field::new("title", Ty::Str).doc("The learner-facing title."),
            Field::new("dir", Ty::Str).doc("The absolute path, which doubles as the working directory."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryObjective",
        "The objective the subject opens on.",
        vec![
            Field::new("slug", Ty::Str),
            Field::new("title", Ty::Str),
            Field::new("goal", Ty::Str).doc("What the learner wants to be able to do."),
            Field::new("targetLevel", Ty::Num).doc("The level every subskill must reach: 4, or 5 for full mastery."),
            Field::new("status", Ty::Str).doc("\"active\" | \"mastered\" | \"paused\"."),
            Field::new("phase", Ty::Named("LarryPhase")),
            Field::new("phaseBadge", Ty::Str).doc("The phase as the learner sees it: Diagnosing, Learning, ..."),
            Field::new("diagnosticSkipped", Ty::Bool).doc("The learner chose \"start me at the beginning\"."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryKbStatus",
        "Whether this subject has a searchable corpus. An empty `search` result means no corpus, not no match.",
        vec![
            Field::new("provider", Ty::Str).doc("The retrieval provider's name; `none` when there is no corpus."),
            Field::new("note", Ty::Str).optional().doc("Why it is empty, when it is."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryContext",
        "Everything to read before teaching: the subject, the active objective, the phase, the target level and the last sitting.",
        vec![
            Field::new("subject", Ty::Named("LarrySubject")),
            Field::new("objective", Ty::Named("LarryObjective")).optional().doc("Absent when the subject has no active objective."),
            Field::new("phase", Ty::Named("LarryPhase")),
            Field::new("targetLevel", Ty::Num).doc("The active objective's target level; 0 when there is none."),
            Field::new("sitting", Ty::Named("LarrySitting")).optional().doc("The last sitting recorded on disk, if any."),
            Field::new("kb", Ty::Named("LarryKbStatus")),
            Field::new("now", Ty::Str).doc("RFC 3339 UTC, the library's clock."),
            Field::new("today", Ty::Str).doc("`YYYY-MM-DD` UTC: the day due reviews are counted against."),
        ],
    ));
    registry.interface(Interface::object(
        "LarrySitting",
        "One recorded sitting: an ACP session with a time budget. Live state is the app's; this is the last one on disk.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("mode", Ty::Str).doc("\"learn\" | \"review\" | \"practice\" | \"diagnose\" | \"assess\"."),
            Field::new("objective", Ty::Str).optional(),
            Field::new("budgetMin", Ty::Num).doc("The minutes the learner had."),
            Field::new("started", Ty::Str).doc("RFC 3339."),
            Field::new("ended", Ty::Str).doc("RFC 3339."),
            Field::new("outcome", Ty::Str).doc("\"completed\" when it reached a lesson record, \"abandoned\" when Larry closed mid-sitting."),
            Field::new("nextTime", Ty::Str).optional().doc("The line the tutor wrote for the next sitting."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryMemory",
        "The spaced-repetition card behind a subskill: when it falls due and how well it is remembered.",
        vec![
            Field::new("stability", Ty::Num).doc("Days of memory before recall falls to the 90% target. Higher is better."),
            Field::new("difficulty", Ty::Num).doc("How hard the material is for this learner, 1-10."),
            Field::new("lastReview", Ty::Str).doc("RFC 3339, when it was last tested."),
            Field::new("due", Ty::Str).doc("RFC 3339, when it next falls due."),
            Field::new("reps", Ty::Num).doc("Graded answers applied so far."),
            Field::new("lapses", Ty::Num),
            Field::new("state", Ty::Str).doc("\"new\" | \"learning\" | \"review\" | \"relearning\"."),
            Field::new("intervalDays", Ty::Num).doc("Days between the last answer and the due date; 0 on the minute-long steps."),
            Field::new("retrievability", Ty::Num).doc("The chance the learner still recalls it now, 0-1."),
            Field::new("overdueDays", Ty::Num).optional().doc("Whole days past due; absent while it is still ahead."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryMisconception",
        "A wrong idea the learner actually expressed, kept so review can attack it.",
        vec![
            Field::new("text", Ty::Str),
            Field::new("at", Ty::Str).doc("RFC 3339, when it was exposed."),
            Field::new("exposedBy", Ty::Str).optional().doc("The question id that exposed it."),
            Field::new("resolvedAt", Ty::Str).optional().doc("Absent while it still stands."),
            Field::new("open", Ty::Bool),
        ],
    ));
    registry.interface(Interface::object(
        "LarryRaise",
        "Whether the next level is earned yet, answered by the library's own rule (`evidence::can_raise`).",
        vec![
            Field::new("allowed", Ty::Bool),
            Field::new("to", Ty::Num).doc("The level a raise would reach."),
            Field::new("blocker", Ty::Str).optional().doc("Why it is refused, in the rule's own words. Absent when allowed."),
        ],
    ));
    registry.interface(Interface::object(
        "LarrySkill",
        "One subskill: the level the evidence supports, what is behind it, and what the next level still needs.",
        vec![
            Field::new("id", Ty::Str).doc("The id every other call takes."),
            Field::new("name", Ty::Str),
            Field::new("parent", Ty::Str).optional(),
            Field::new("level", Ty::Num).doc("0 unaware, 1 heard of it, 2 can follow along, 3 can do with help, 4 can do independently, 5 can teach it back."),
            Field::new("levelLabel", Ty::Str).doc("That level's name."),
            Field::new("evidenceCount", Ty::Num).doc("Every recorded entry, `told` included."),
            Field::new("passesSinceLastChange", Ty::Num).doc("Countable passes recorded after the last level change: what a raise counts."),
            Field::new("prerequisites", Ty::array(Ty::Str)).doc("Subskills the plan says come first, from the plan nodes that feed this one. Empty when the plan does not say."),
            Field::new("misconceptions", Ty::array(Ty::Named("LarryMisconception"))),
            Field::new("lastLevelChange", Ty::Str).optional().doc("RFC 3339. Only evidence after it can earn the next level."),
            Field::new("lastReviewed", Ty::Str).optional().doc("`YYYY-MM-DD`."),
            Field::new("nextReview", Ty::Str).optional().doc("`YYYY-MM-DD`, a projection of `memory.due`."),
            Field::new("due", Ty::Bool),
            Field::new("overdueDays", Ty::Num).doc("0 while it is due today; 0 when it is not due."),
            Field::new("memory", Ty::Named("LarryMemory")).optional().doc("Absent until something is graded."),
            Field::new("nextRaise", Ty::Named("LarryRaise")),
        ],
    ));
    registry.interface(Interface::object(
        "LarrySkillMap",
        "The objective's map: every subskill with its earned level, what is due, and whether the next level is earned. Read it before deciding what to test.",
        vec![
            Field::new("objective", Ty::Str),
            Field::new("topic", Ty::Str),
            Field::new("targetLevel", Ty::Num),
            Field::new("percent", Ty::Num).doc("The mean level as a percentage of level 5."),
            Field::new("mastered", Ty::Bool).doc("Every subskill at the target level."),
            Field::new("askSeq", Ty::Num).doc("The last question number handed out in this objective."),
            Field::new("subskills", Ty::array(Ty::Named("LarrySkill"))),
            Field::new("note", Ty::Str).doc("What this API cannot do, in one line: it reads the map, it never moves a level."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryEvidenceEntry",
        "One recorded answer, read-only. `told` entries carry no result; they are the anchor the spacing rule counts from.",
        vec![
            Field::new("subskill", Ty::Str),
            Field::new("at", Ty::Str).doc("RFC 3339."),
            Field::new("kind", Ty::Str).doc("\"diagnostic\" | \"check\" | \"recall\" | \"review\" | \"practice\" | \"assessment\" | \"teachback\" | \"integrative\" | \"told\" | \"imported\"."),
            Field::new("result", Ty::Str).optional().doc("\"pass\" | \"partial\" | \"fail\". Absent on a `told` or imported entry."),
            Field::new("prompted", Ty::Bool).doc("Computed when the entry was recorded, never claimed by a model."),
            Field::new("spaced", Ty::Bool).doc("Answered far enough from the last telling to count as unprompted recall."),
            Field::new("countable", Ty::Bool).doc("A graded pass the level rule would count."),
            Field::new("note", Ty::Str).optional(),
            Field::new("tags", Ty::array(Ty::Str)).doc("`edge_case`, `challenge_defended`, `integrative`, `revealed`."),
            Field::new("questionId", Ty::Str).optional(),
            Field::new("seq", Ty::Num).optional().doc("The question's position in the objective's stream."),
            Field::new("move", Ty::Str).optional().doc("The Socratic move the question made."),
            Field::new("reason", Ty::Str).optional().doc("Why the tutor told, on a `told` entry."),
            Field::new("session", Ty::Str).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarryMisconceptionRow",
        "A misconception and the subskill it belongs to.",
        vec![
            Field::new("subskill", Ty::Str),
            Field::new("text", Ty::Str),
            Field::new("at", Ty::Str),
            Field::new("exposedBy", Ty::Str).optional(),
            Field::new("resolvedAt", Ty::Str).optional(),
            Field::new("open", Ty::Bool),
        ],
    ));
    registry.interface(Interface::object(
        "LarryReviewRow",
        "One subskill whose spaced review has fallen due, most overdue first.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("name", Ty::Str),
            Field::new("level", Ty::Num),
            Field::new("overdueDays", Ty::Num).doc("0 while it is due today."),
            Field::new("lastReviewed", Ty::Str).optional(),
            Field::new("nextReview", Ty::Str).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarryPlanNode",
        "One step of the plan.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("label", Ty::Str),
            Field::new("subskill", Ty::Str).optional().doc("The skill-map subskill this node trains."),
            Field::new("deps", Ty::array(Ty::Str)).doc("Node ids that must be done first."),
            Field::new("state", Ty::Str).doc("\"todo\" | \"current\" | \"done\"."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryPlan",
        "The learning plan: a DAG of nodes, validated on every write.",
        vec![
            Field::new("objective", Ty::Str),
            Field::new("nodes", Ty::array(Ty::Named("LarryPlanNode"))).doc("In authoring order."),
            Field::new("current", Ty::Str).optional().doc("The node to work on now."),
            Field::new("order", Ty::array(Ty::Str)).doc("The node ids in dependency order, dependencies first."),
            Field::new("mermaid", Ty::Str).doc("The plan as a mermaid graph, for showing the learner."),
            Field::new("notes", Ty::array(Ty::Str)).doc("What an edit had to do to keep the plan valid, and what it found already true. Empty for a read."),
        ],
    ));
    registry.interface(Interface::alias(
        "LarryPlanOpKind",
        "The edits `plan.edit` understands. Each is validated before anything is written, and a cycle is refused with the loop named.",
        "\"add_node\" | \"remove_node\" | \"add_edge\" | \"remove_edge\" | \"reorder\"",
    ));
    registry.interface(Interface::object(
        "LarryPlanEdit",
        "One edit. `add_edge` means \"`to` needs `from` first\"; `reorder` moves a node to `position` in authoring order.",
        vec![
            Field::new("op", Ty::Named("LarryPlanOpKind")),
            Field::new("id", Ty::Str).optional().doc("The node: to add (defaults from `label`), to remove, or to move."),
            Field::new("label", Ty::Str).optional().doc("The learner-facing label, for `add_node`."),
            Field::new("subskill", Ty::Str).optional().doc("The skill-map subskill the node trains, for `add_node`."),
            Field::new("deps", Ty::array(Ty::Str)).optional().doc("Prerequisite node ids, for `add_node`."),
            Field::new("from", Ty::Str).optional().doc("The prerequisite node, for the edge ops."),
            Field::new("to", Ty::Str).optional().doc("The dependent node, for the edge ops."),
            Field::new("position", Ty::Num).optional().doc("The index in authoring order, for `reorder`."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryProblemSummary",
        "A practice problem as shown while it is open: the statement, never the solution.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("statement", Ty::Str),
            Field::new("subskill", Ty::Str).optional(),
            Field::new("outcome", Ty::Str).doc("\"pending\" | \"passed\" | \"partial\" | \"failed\"."),
            Field::new("created", Ty::Str),
            Field::new("concluded", Ty::Str).optional(),
            Field::new("solutionHidden", Ty::Bool).doc("True while the problem is open. It is revealed only once it is concluded."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryProblem",
        "One problem in full. `solution` is absent while the problem is pending: practice would become reading.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("statement", Ty::Str),
            Field::new("subskill", Ty::Str).optional(),
            Field::new("outcome", Ty::Str),
            Field::new("created", Ty::Str),
            Field::new("concluded", Ty::Str).optional(),
            Field::new("notes", Ty::Str).optional().doc("What the attempt showed."),
            Field::new("solution", Ty::Str).optional().doc("The committed worked solution. Present only once the problem is concluded."),
            Field::new("solutionHidden", Ty::Bool),
        ],
    ));
    registry.interface(Interface::object(
        "LarryProblemDraft",
        "The problem to set. The solution is committed in the same write, before the learner sees the statement.",
        vec![
            Field::new("statement", Ty::Str).doc("The problem as the learner sees it. Name the constraints, never the idea needed."),
            Field::new("solution", Ty::Str).doc("The full worked answer, with its reasoning: what gets revealed at the end."),
            Field::new("subskill", Ty::Str).optional().doc("The subskill it trains. Refused if it is not in the map."),
            Field::new("id", Ty::Str).optional().doc("File-name id; defaults to a slug of the statement."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryPropositionDraft",
        "A claim the lesson established, worth carrying forward.",
        vec![
            Field::new("text", Ty::Str),
            Field::new("id", Ty::Str).optional().doc("Defaults to a slug of the text; an id already in the graph is skipped."),
            Field::new("sources", Ty::array(Ty::Str)).optional().doc("Locators of the passages that support it."),
            Field::new("subskill", Ty::Str).optional().doc("The subskill it belongs to. Refused if it is not in the map."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryChainDraft",
        "Reasoning over propositions: premises that lead to a conclusion. Add the propositions first.",
        vec![
            Field::new("conclusion", Ty::Str).doc("The proposition id the premises support."),
            Field::new("premises", Ty::array(Ty::Str)).optional().doc("Proposition ids, each already in the graph or in this batch."),
            Field::new("id", Ty::Str).optional(),
            Field::new("sources", Ty::array(Ty::Str)).optional(),
            Field::new("subskill", Ty::Str).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarryGraphBatch",
        "Everything one lesson established, in one write: propositions, then the chains over them.",
        vec![
            Field::new("propositions", Ty::array(Ty::Named("LarryPropositionDraft"))).optional(),
            Field::new("chains", Ty::array(Ty::Named("LarryChainDraft"))).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarryGraphRow",
        "An item the batch wrote, deduped on its id.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("subskill", Ty::Str).optional(),
            Field::new("added", Ty::Bool).doc("False when the id was already in the graph."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryGraphAck",
        "What the batch wrote, item by item. An id already in the graph is skipped, not an error.",
        vec![
            Field::new("propositions", Ty::array(Ty::Named("LarryGraphRow"))),
            Field::new("chains", Ty::array(Ty::Named("LarryGraphRow"))),
            Field::new("added", Ty::Num),
            Field::new("skipped", Ty::Num),
        ],
    ));
    registry.interface(Interface::object(
        "LarryGraphProposition",
        "A proposition in the graph.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("text", Ty::Str),
            Field::new("sources", Ty::array(Ty::Str)).doc("Citation locators, with the subskill tag stripped."),
            Field::new("subskill", Ty::Str).optional(),
            Field::new("subskills", Ty::array(Ty::Str)).doc("Every subskill id tagged on this proposition."),
            Field::new("created", Ty::Str),
        ],
    ));
    registry.interface(Interface::object(
        "LarryGraphChain",
        "A reasoning chain in the graph.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("premises", Ty::array(Ty::Str)),
            Field::new("conclusion", Ty::Str),
            Field::new("sources", Ty::array(Ty::Str)),
            Field::new("subskill", Ty::Str).optional(),
            Field::new("subskills", Ty::array(Ty::Str)).doc("Every subskill id tagged on this chain."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryGraphView",
        "What the graph says about one subskill: the propositions filed under it, and the chains that end in one.",
        vec![
            Field::new("subskill", Ty::Str),
            Field::new("propositions", Ty::array(Ty::Named("LarryGraphProposition"))),
            Field::new("chains", Ty::array(Ty::Named("LarryGraphChain"))),
            Field::new("total", Ty::Num).doc("How many propositions the whole subject's graph holds."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryLessonDraft",
        "The lesson record to draft. Drafting is pure: nothing is written until the direct `learn_lesson_save` tool persists it.",
        vec![
            Field::new("title", Ty::Str),
            Field::new("taught", Ty::array(Ty::Str)).doc("What the learner actually worked through, one line each. Required."),
            Field::new("evidence", Ty::array(Ty::Str)).optional().doc("What the checks showed, one line each, in the tutor's words."),
            Field::new("misconceptions", Ty::array(Ty::Str)).optional(),
            Field::new("next", Ty::array(Ty::Str)).optional().doc("The one thing to do next."),
            Field::new("date", Ty::Str).optional().doc("`YYYY-MM-DD`; defaults to today."),
            Field::new("slug", Ty::Str).optional().doc("The file-name slug; defaults to a slug of the title."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryLessonOut",
        "The finished draft, ready to hand to `learn_lesson_save` as its arguments.",
        vec![
            Field::new("title", Ty::Str),
            Field::new("taught", Ty::array(Ty::Str)),
            Field::new("evidence", Ty::array(Ty::Str)),
            Field::new("misconceptions", Ty::array(Ty::Str)),
            Field::new("next", Ty::array(Ty::Str)),
            Field::new("date", Ty::Str),
            Field::new("slug", Ty::Str),
            Field::new("fileName", Ty::Str).doc("`<date>-<slug>.md`."),
            Field::new("path", Ty::Str).doc("Where `learn_lesson_save` will write it, inside the objective."),
            Field::new("exists", Ty::Bool).doc("A record with this name is already on disk: change the title or the slug, or the save will be refused."),
            Field::new("warnings", Ty::array(Ty::Str)).doc("What the draft cannot check by itself, if anything."),
        ],
    ));
    registry.interface(Interface::object(
        "LarryKbHit",
        "One passage from the learner's sources. `locator` is what a citation shows.",
        vec![
            Field::new("id", Ty::Str),
            Field::new("title", Ty::Str),
            Field::new("snippet", Ty::Str),
            Field::new("score", Ty::Num).doc("Relevance, best first."),
            Field::new("source", Ty::Str),
            Field::new("locator", Ty::Str),
            Field::new("link", Ty::Str).doc("The place itself as a `larry-src:` link: what a citation's Markdown points at, so the learner can open the page."),
            Field::new("subskill", Ty::Str).optional(),
        ],
    ));
    registry.interface(Interface::object(
        "LarryKbAnchor",
        "A passage that grounds one subskill.",
        vec![
            Field::new("subskill", Ty::Str),
            Field::new("locator", Ty::Str),
            Field::new("title", Ty::Str),
            Field::new("snippet", Ty::Str),
            Field::new("source", Ty::Str),
            Field::new("link", Ty::Str).doc("The place itself as a `larry-src:` link."),
        ],
    ));
}

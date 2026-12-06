//! The API code mode exposes, declared once: one `Binding` per operation, each pointing at the
//! [`Endpoint`] that implements it.
//!
//! What is *not* here is the point (CODEMODE.md §11.2–§11.4). There is no binding that grades an
//! answer, records evidence, tells the learner something, changes a phase, raises a level, creates an
//! objective or a map, or exports/imports state. Those are verdicts the learner sees, and they stay
//! direct tools. Everything below reads what the library already recorded, or writes an artifact the
//! host can validate alone: the plan DAG, a problem with its committed solution, the knowledge graph,
//! a lesson draft.

use crate::binding::{Binding, Endpoint, Field, Registry, Ty};
use crate::types;

/// An optional `objective` selector, the last parameter of the calls that take one.
fn objective_param() -> Field {
    Field::new("objective", Ty::Str)
        .optional()
        .doc("Objective slug; defaults to the subject's active objective.")
}

/// The registry every entry point builds: `larry.d.ts`, the sandbox's host object, the tool
/// description.
pub fn registry() -> Registry {
    let mut registry = Registry::new();
    types::declare(&mut registry);

    registry.bind(
        Binding::new(
            "",
            "context",
            "Reads the subject, the active objective, its phase and target level, the last sitting \
             recorded, and whether a corpus is searchable. Call it first in every session: it is one \
             read, and it tells you which objective the skills belong to.",
            Vec::new(),
            Ty::Named("LarryContext"),
        ),
        Endpoint::Context,
    );

    registry.bind(
        Binding::new(
            "skillmap",
            "get",
            "Reads the objective's map: every subskill with the level the evidence supports, its \
             memory and due date, the misconceptions it exposed, the prerequisites the plan gives it, \
             and `nextRaise` — the library's own answer to \"is the next level earned yet\". Read it \
             before deciding what to test. It cannot change a level.",
            vec![objective_param()],
            Ty::Named("LarrySkillMap"),
        ),
        Endpoint::SkillmapGet,
    );

    registry.bind(
        Binding::new(
            "evidence",
            "list",
            "Reads what has already been recorded for a subskill: the graded answers, the tellings, \
             and for each one whether it was spaced and whether it counts toward a raise. Filter it \
             here rather than logging the whole trail.",
            vec![
                Field::new("opts", Ty::obj([
                    Field::new("subskill", Ty::Str).optional().doc("One subskill; default every subskill."),
                    Field::new("sinceLastChange", Ty::Bool).optional().doc("Only entries after the last level change, which are the only ones a raise counts. Default false."),
                    Field::new("limit", Ty::Num).optional().doc("At most this many, newest first. Default 50."),
                    Field::new("objective", Ty::Str).optional(),
                ]))
                .optional(),
            ],
            Ty::array(Ty::Named("LarryEvidenceEntry")),
        ),
        Endpoint::EvidenceList,
    );

    registry.bind(
        Binding::new(
            "evidence",
            "misconceptions",
            "Reads the wrong ideas the learner actually expressed, per subskill, with what exposed them \
             and whether a later check showed them gone. These are what review should attack.",
            vec![
                Field::new(
                    "opts",
                    Ty::obj([
                        Field::new("subskill", Ty::Str).optional(),
                        Field::new("openOnly", Ty::Bool).optional().doc("Only the ones that still stand. Default true."),
                        Field::new("objective", Ty::Str).optional(),
                    ]),
                )
                .optional(),
            ],
            Ty::array(Ty::Named("LarryMisconceptionRow")),
        ),
        Endpoint::EvidenceMisconceptions,
    );

    registry.bind(
        Binding::new(
            "review",
            "due",
            "Lists the subskills whose spaced review has fallen due, most overdue first. Re-test them \
             unannounced, starting at the top; a failed review lowers the level. Empty means nothing is \
             due: teach, or look at the map for what is below target.",
            vec![
                Field::new(
                    "opts",
                    Ty::obj([
                        Field::new("limit", Ty::Num).optional().doc("At most this many. Default 10, at most 100."),
                        Field::new("objective", Ty::Str).optional(),
                    ]),
                )
                .optional(),
            ],
            Ty::array(Ty::Named("LarryReviewRow")),
        ),
        Endpoint::ReviewDue,
    );

    registry.bind(
        Binding::new(
            "plan",
            "get",
            "Reads the learning plan: its nodes, which one is current, the dependency order and the \
             mermaid the learner can be shown.",
            vec![objective_param()],
            Ty::Named("LarryPlan"),
        ),
        Endpoint::PlanGet,
    );

    registry.bind(
        Binding::new(
            "plan",
            "edit",
            "Applies validated edits to the plan and returns the new plan. Every edit is checked before \
             anything is written: an unknown node or subskill id is refused with the ids that exist, and \
             a cycle is refused with the loop named and the `remove_edge` that would break it. Ops apply \
             in order, so a batch building a DAG is added before its edges.",
            vec![
                Field::new("ops", Ty::array(Ty::Named("LarryPlanEdit"))).doc("The edits, in order."),
                Field::new("objective", Ty::Str).optional(),
            ],
            Ty::Named("LarryPlan"),
        ),
        Endpoint::PlanEdit,
    );

    registry.bind(
        Binding::new(
            "problems",
            "list",
            "Lists the practice problems set for this objective, newest first, with the solution hidden. \
             Use it to see what is still open before setting another.",
            vec![
                Field::new(
                    "opts",
                    Ty::obj([
                        Field::new("subskill", Ty::Str).optional(),
                        Field::new("objective", Ty::Str).optional(),
                        Field::new("limit", Ty::Num).optional().doc("Default 20, at most 100."),
                    ]),
                )
                .optional(),
            ],
            Ty::array(Ty::Named("LarryProblemSummary")),
        ),
        Endpoint::ProblemsList,
    );

    registry.bind(
        Binding::new(
            "problems",
            "get",
            "Reads one problem. The committed solution is withheld while it is pending and revealed once \
             it is concluded: that order is the point of practice.",
            vec![
                Field::new("id", Ty::Str).doc("The problem's id, as `problems.add` returned it."),
                Field::new("opts", Ty::obj([Field::new("objective", Ty::Str).optional()])).optional(),
            ],
            Ty::Named("LarryProblem"),
        ),
        Endpoint::ProblemsGet,
    );

    registry.bind(
        Binding::new(
            "problems",
            "add",
            "Sets a practice problem and commits its worked solution in the same write, before the learner \
             sees the statement. The statement must not name the idea needed. Returns it with the solution \
             hidden; concluding it is the direct `learn_conclude` tool's job.",
            vec![
                Field::new("problem", Ty::Named("LarryProblemDraft")),
                Field::new("opts", Ty::obj([Field::new("objective", Ty::Str).optional()])).optional(),
            ],
            Ty::Named("LarryProblemSummary"),
        ),
        Endpoint::ProblemsAdd,
    );

    registry.bind(
        Binding::new(
            "graph",
            "add",
            "Appends what the lesson established to the subject's knowledge graph, in one write: \
             propositions first, then the chains over them. Ids default from the text and dedupe on the \
             graph, and a `subskill` must be in the map, so the graph stays tagged to the map. Build it \
             from what the learner established, not from what you said.",
            vec![Field::new("batch", Ty::Named("LarryGraphBatch"))],
            Ty::Named("LarryGraphAck"),
        ),
        Endpoint::GraphAdd,
    );

    registry.bind(
        Binding::new(
            "graph",
            "query",
            "Reads the graph for one subskill: the propositions filed under it and the chains that end in \
             one of them. Use it to see what was already established before re-deriving it.",
            vec![Field::new(
                "opts",
                Ty::obj([
                    Field::new("subskill", Ty::Str).doc("The subskill id."),
                    Field::new("limit", Ty::Num).optional().doc("At most this many rows per list. Default 50."),
                ]),
            )],
            Ty::Named("LarryGraphView"),
        ),
        Endpoint::GraphQuery,
    );

    registry.bind(
        Binding::new(
            "lesson",
            "draft",
            "Builds a lesson-record draft from what happened: the title, what was worked through, what the \
             checks showed, the misconceptions and the next step. Pure: nothing is written. The draft's \
             fields are exactly `learn_lesson_save`'s arguments, so hand it to that tool to persist it.",
            vec![Field::new("draft", Ty::Named("LarryLessonDraft"))],
            Ty::Named("LarryLessonOut"),
        ),
        Endpoint::LessonDraft,
    );

    registry.bind(
        Binding::new(
            "kb",
            "search",
            "Searches the subject's indexed sources. Returns up to `k` hits (default 5) with a locator and a \
             snippet, best first; filter them here and log only what you need. An empty list means no match \
             or no corpus — `context().kb.note` says which.",
            vec![
                Field::new("query", Ty::Str).doc("Words to look for, in the learner's language."),
                Field::new(
                    "opts",
                    Ty::obj([
                        Field::new("k", Ty::Num).optional().doc("At most this many. Default 5, at most 50."),
                        Field::new("subskill", Ty::Str).optional().doc("Only passages filed under this subskill."),
                    ]),
                )
                .optional(),
            ],
            Ty::array(Ty::Named("LarryKbHit")),
        ),
        Endpoint::KbSearch,
    );

    registry.bind(
        Binding::new(
            "kb",
            "anchors",
            "Reads the passages that ground one subskill: what the material actually says about it, for \
             planning a question or checking your own claim before you assert it.",
            vec![
                Field::new("subskill", Ty::Str).doc("The subskill id."),
                Field::new("opts", Ty::obj([Field::new("k", Ty::Num).optional().doc("At most this many. Default 3, at most 20.")])).optional(),
            ],
            Ty::array(Ty::Named("LarryKbAnchor")),
        ),
        Endpoint::KbAnchors,
    );

    registry
}

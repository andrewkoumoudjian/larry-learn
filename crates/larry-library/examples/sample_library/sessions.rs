//! The `sessions/` of the sample library: one file per ACP sitting, in the shape of
//! `larry-backend`'s store, and the `sittings.jsonl` index the dashboard reads.
//!
//! The events use BACKEND_SEAM.md §3.4's emitted names and the store's line shape, so a reader
//! written against the adapter reads this fixture unchanged. The last Linear Algebra session is the one that is still running in
//! `fixtures/larry/socratic-session.json`: it stops where the question dock took over, with no
//! `session.step.ended` and no `session.execution.succeeded`.

use serde_json::json;

use larry_library::{Result, SittingMode, Subject};

use super::{SittingPlan, Story, TODAY_DAY, write_session, write_sitting};

/// The Linear Algebra sessions: the diagnostic, two lessons, the basis sitting, a review.
pub fn la(subject: &Subject, story: &Story) -> Result<()> {
    write_session(
        subject,
        story,
        "ses_01j8v01lad1ag",
        "Linear Algebra › Placement",
        (1, 18, 45),
        &[
            ("session.created", json!({ "agent": "diagnose" })),
            (
                "session.prompted",
                json!({ "text": "start the placement: three questions, no teaching" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "diagnose", "model": { "id": "claude-sonnet-5-5", "providerID": "anthropic" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_diag_1", "name": "learn_ask", "input": { "subskill": "span", "move": "diagnostic", "kind": "free", "prompt": "What does span{(1,0),(0,1)} look like?" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_diag_1", "content": [{ "type": "text", "text": "q_0001 handed to the question dock" }] }),
            ),
            (
                "session.execution.succeeded",
                json!({ "reason": "end_turn" }),
            ),
        ],
    )?;
    write_session(
        subject,
        story,
        "ses_01j8v02lad2ba",
        "Linear Algebra › Span and the first basis",
        (2, 19, 30),
        &[
            ("session.created", json!({ "agent": "learn" })),
            (
                "session.prompted",
                json!({ "text": "Learning sitting, 40 minutes" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "learn", "model": { "id": "claude-sonnet-5-5", "providerID": "anthropic" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_lesson_2", "name": "learn_ask", "input": { "subskill": "span", "move": "explain_why", "kind": "free", "prompt": "Why do two non-parallel vectors fill the plane?" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_lesson_2", "content": [{ "type": "text", "text": "graded pass; span 1 -> 2" }] }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_lesson_3", "name": "learn_lesson_save", "input": { "title": "Span, planes, and the first basis" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_lesson_3", "content": [{ "type": "text", "text": "lessons/2026-11-03-span-planes-and-the-first-basis.md" }] }),
            ),
            (
                "session.execution.succeeded",
                json!({ "reason": "end_turn" }),
            ),
        ],
    )?;
    // The sitting the desktop fixture shows: still blocked on the dock, so it has no closing events.
    write_session(
        subject,
        story,
        "ses_01j9m4q7b3k2c8xr5d6nvw0t",
        "Linear Algebra › Basis",
        (TODAY_DAY, 4, 52),
        &[
            ("session.created", json!({ "agent": "learn" })),
            (
                "session.prompted",
                json!({ "text": "Basis sitting, I have about 40 minutes" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "learn", "model": { "id": "claude-sonnet-5-5", "providerID": "anthropic" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_basis_41", "name": "learn_ask", "input": { "subskill": "basis", "move": "predict", "kind": "choice", "prompt": "What set of points do (1,0,0), (0,1,0) and (1,1,0) reach?" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_basis_41", "content": [{ "type": "text", "text": "answered R^3; graded fail" }] }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_basis_42", "name": "learn_explain", "input": { "subskill": "basis", "reason": "after_attempts" } }),
            ),
            (
                "session.tool.failed",
                json!({ "id": "call_basis_42", "error": { "message": "ask a narrower question first" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_basis_47", "name": "learn_skillmap_update", "input": { "subskill": "basis", "to": 3 } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_basis_47", "content": [{ "type": "text", "text": "basis 2 -> 3" }] }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_basis_49", "name": "learn_ask", "input": { "subskill": "coordinates", "move": "predict", "kind": "choice", "prompt": "The same point in two bases of R^2: what changes?" } }),
            ),
        ],
    )?;
    let review = "ses_01j9w30lad4tx";
    la_review(subject, story, review)?;
    write_sitting(
        subject,
        story,
        SittingPlan {
            session: review,
            mode: SittingMode::Review,
            budget_min: 30,
            start: (31, 19, 0),
            end: (31, 19, 44),
            due: vec!["independence".to_owned(), "basis".to_owned()],
            next_time: "reopen the dependence test before anything new: two fails now point at the same slip",
        },
    )
}

/// The review sitting that lowered `independence`.
fn la_review(subject: &Subject, story: &Story, id: &'static str) -> Result<()> {
    write_session(
        subject,
        story,
        id,
        "Linear Algebra › Review, due subskills",
        (31, 19, 45),
        &[
            ("session.created", json!({ "agent": "review" })),
            (
                "session.prompted",
                json!({ "text": "review sitting, 30 minutes" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "review", "model": { "id": "claude-sonnet-5-5", "providerID": "anthropic" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_review_1", "name": "learn_ask", "input": { "subskill": "independence", "move": "review", "kind": "free", "prompt": "Cold: which condition makes a set independent?" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_review_1", "content": [{ "type": "text", "text": "graded fail; independence 4 -> 3" }] }),
            ),
            (
                "session.execution.succeeded",
                json!({ "reason": "end_turn" }),
            ),
        ],
    )
}

/// The Rust sessions: the lesson, the assessment, and the review that dropped the objective back.
pub fn rust(subject: &Subject, story: &Story) -> Result<()> {
    write_session(
        subject,
        story,
        "ses_01ja10rs1ownr",
        "Rust ownership › Moves and borrows",
        (17, 19, 30),
        &[
            ("session.created", json!({ "agent": "learn" })),
            (
                "session.prompted",
                json!({ "text": "Learning sitting, 40 minutes: the borrow checker as a proof" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "learn", "model": { "id": "gpt-6-astra", "providerID": "openai" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_rust_1", "name": "learn_ask", "input": { "subskill": "borrows", "move": "find_flaw", "kind": "free", "prompt": "Find the borrow that cannot be made to compile, and say why." } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_rust_1", "content": [{ "type": "text", "text": "found it; borrows 3 -> 4" }] }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_rust_2", "name": "learn_lesson_save", "input": { "title": "Moves, borrows, and the checker as a proof" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_rust_2", "content": [{ "type": "text", "text": "lessons/2026-11-18-moves-borrows-and-the-checker-as-a-proof.md" }] }),
            ),
            (
                "session.execution.succeeded",
                json!({ "reason": "end_turn" }),
            ),
        ],
    )?;
    write_session(
        subject,
        story,
        "ses_01ja40rs4assess",
        "Rust ownership › Assessment",
        (32, 18, 45),
        &[
            ("session.created", json!({ "agent": "assess" })),
            (
                "session.prompted",
                json!({ "text": "finish the assessment: one question per subskill" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "assess", "model": { "id": "claude-opus-5-5", "providerID": "anthropic" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_assess_1", "name": "learn_phase", "input": { "event": "finish_assessment" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_assess_1", "content": [{ "type": "text", "text": "every subskill passed, integrative passed: mastered" }] }),
            ),
            (
                "session.execution.succeeded",
                json!({ "reason": "end_turn" }),
            ),
        ],
    )?;
    write_session(
        subject,
        story,
        "ses_01ja50rs5review",
        "Rust ownership › Review, lifetimes",
        (33, 19, 40),
        &[
            ("session.created", json!({ "agent": "review" })),
            (
                "session.prompted",
                json!({ "text": "review sitting, 30 minutes" }),
            ),
            (
                "session.step.started",
                json!({ "agent": "review", "model": { "id": "claude-opus-5-5", "providerID": "anthropic" } }),
            ),
            (
                "session.tool.called",
                json!({ "id": "call_review_9", "name": "learn_ask", "input": { "subskill": "lifetimes", "move": "review", "kind": "free", "prompt": "Why can the compiler not elide the lifetime on this signature?" } }),
            ),
            (
                "session.tool.success",
                json!({ "id": "call_review_9", "content": [{ "type": "text", "text": "graded fail; lifetimes 4 -> 3; mastered -> reviewing" }] }),
            ),
            (
                "session.execution.succeeded",
                json!({ "reason": "end_turn" }),
            ),
        ],
    )?;
    write_sitting(
        subject,
        story,
        SittingPlan {
            session: "ses_01ja40rs4assess",
            mode: SittingMode::Assess,
            budget_min: 40,
            start: (32, 18, 30),
            end: (32, 19, 10),
            due: vec![
                "moves".to_owned(),
                "borrows".to_owned(),
                "lifetimes".to_owned(),
            ],
            next_time: "the assessment closed the map; one review fail to repair before the next one",
        },
    )
}

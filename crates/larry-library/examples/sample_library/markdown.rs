//! The prose of the sample library: the learner profile, the curriculum markdown, and `sources/`.
//!
//! None of it has a writer in `larry-library` — the curriculum designer and the learner edit these
//! files as markdown, and the crate reads them back (tables included). Keeping it out of
//! `sample_library.rs` keeps that file to the parts that go through the writers.

pub const LEARNER_PROFILE: &str = "\
# Learner profile

**Setup status:** COMPLETE.

- **Default pace:** one 40-minute sitting per subject per day; two when a deadline is inside two
  weeks.
- **Explanation and example preferences:** derive it from an example and a counter-example before
  anything is named. A definition that arrives before the failure case does not stick.
- **Check style:** one question at a time, written answers rather than recognition above level 2.
- **Feedback style:** say what is wrong with the reasoning, not how I did. No encouragement.
- **Accessibility and energy needs:** typing-heavy answers are fine; long sittings are not. Stop at
  the wrap-up cue even mid-thread.
- **General notes:** Linear Algebra is a degree requirement, the Rust subject is for work. The
  university course's notation wins wherever the two differ.
";

/// The Linear Algebra curriculum files.
pub fn la_curriculum() -> [(&'static str, String); 4] {
    [
        ("subject-curriculum.md", LA_CURRICULUM.to_owned()),
        ("curriculum-map.md", LA_MAP.to_owned()),
        ("learner-notes.md", LA_NOTES.to_owned()),
        ("progress.md", LA_PROGRESS.to_owned()),
    ]
}

/// The Rust curriculum files.
pub fn rust_curriculum() -> [(&'static str, String); 4] {
    [
        ("subject-curriculum.md", RUST_CURRICULUM.to_owned()),
        ("curriculum-map.md", RUST_MAP.to_owned()),
        ("learner-notes.md", RUST_NOTES.to_owned()),
        ("progress.md", RUST_PROGRESS.to_owned()),
    ]
}

pub const LA_CATALOG: &str = "\
# Sources

| File | Kind | Scope | Use |
| --- | --- | --- | --- |
| math221-syllabus.md | course handout | weeks 1-12 | scope, weights, exam dates, notation |
| lay-5e-ch4.md | course notes, transcribed | Lay ch. 4 | the definitions and theorems in the course's notation |
| past-exams/ | three midterms, 2024-2026 | all | unlabelled practice items, tagged by subskill |
";

pub const LA_SOURCES_INDEX: &str = "\
# Locators

Page and section locators only. No source text is copied into the lesson state.

- `lay-5e-ch4` §4.3 pp. 196-203 — linear independence, bases
- `lay-5e-ch4` §4.5 pp. 231-238 — dimension of a subspace
- `lay-5e-ch4` §4.6 pp. 251-258 — rank, nullity, the rank theorem
- `past-exams/2025-midterm1.pdf` problem 4 — a spanning/redundancy item, tagged `basis`
";

pub const LA_SYLLABUS: &str = "\
# MATH 221 — Linear Algebra

Course handout, excerpts. Lectures Tuesday and Thursday, 10:00. Sections 2 and 3 concern vector
spaces and are the part this objective covers.

## Assessment

- Midterm 1, week 7: span, linear independence, basis, dimension. 25% of the grade.
- Final, week 12: everything, 40% of the grade. Two questions are always a spanning/redundancy
  argument.

## Notation

Column vectors. `det A`, never `|A|`. Spans written `span{v1, ..., vk}`. Eigenvalues as `lambda`,
never `l`.
";

pub const LA_CURRICULUM: &str = "\
# Linear Algebra curriculum

## Outcome and scope

Be able to decide, with a reason, whether a set spans a space, is independent, or is a basis of it,
and to move between bases without being told which one to use. Scoped to vector spaces over R,
dimension at most 4, and to the definitions the course actually writes down.

## Subject-specific teaching modifiers

- Proofs before algorithms: a coordinate computation comes after the argument that it is unique.
- The course's notation wins (`det A`, `span{...}`, `lambda`).
- Never accept \"it has three vectors so it is a basis\"; that is the misconception this subject
  exists to dissolve.

## Progression and evidence rules

SOCRATIC.md §3.2, unchanged: two independent passes since the last level change, one of them
unprompted, a teach-back and an edge case at level 5. A failed review lowers the level by one and
is not argued with.

## Source directive

Teach from `sources/math221-syllabus.md` and the transcribed chapter notes; cite the section when a
definition is used. Past-exam items are practice only, never the source of a definition.

## Safety constraints

Nothing outside the course scope is assessed. No exam predictions presented as certainties.
";

pub const LA_MAP: &str = "\
# Linear Algebra curriculum map

| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
| Unit 2 — Vector spaces | — | Decide spanning, independence and basis with a reason | A redundancy argument, given cold |
| Unit 3 — Dimension and rank | Unit 2 | Use dimension and rank-nullity to count before computing | rank/nullity of an unseen matrix |
| Unit 4 — Eigen | Units 2, 3 | Diagonalize deliberately and read the eigenvalues back | a 3x3 diagonalization with a repeated eigenvalue |
";

pub const LA_NOTES: &str = "\
# Linear Algebra learner notes

## Subject preferences

Wants the counter-example first. Prefers to write a short argument over picking an option, once
the material is above level 2.

## Learner-reported needs

Says the midterm is \"more about the arguments than the arithmetic\". Says the course's notation for
spans was not what the textbook used, and asks to be corrected when it slips.

Self-reports are not mastery evidence.

## Route decisions

- 2026-11-02: start at Unit 2 rather than Unit 1 (the placement found the prerequisites solid).
- 2026-11-21: coordinates before the change-of-basis matrix, because the coordinate pair is where
  the misconception about a point's identity shows up.
";

pub const LA_PROGRESS: &str = "\
# Linear Algebra progress

## Initial placement

| Dependency / concept | Observed evidence | Date | Starting-point implication |
| --- | --- | --- | --- |
| span of two vectors in R^2 | read span{(1,0),(0,1)} as the plane, unprompted | 2026-11-02 | place span at 1, skip Unit 1 |
| independence of a multiple pair | called (1,0),(2,0) independent because the entries differ | 2026-11-02 | place independence at 1, teach the zero-combination test |
| basis conditions | no account of why a spanning set can fail to be one | 2026-11-02 | start basis at 0 |

## Concept evidence

| Concept | Status | Observed evidence | Date | Next action |
| --- | --- | --- | --- | --- |
| span | 4/5 | explained why a redundant vector changes nothing | 2026-11-15 | review at 14 days |
| independence | 3/5 | review fail: re-derived the dependence test backwards | 2026-12-02 | re-test cold after a repair |
| basis | 3/5 | held the redundancy argument under a challenge | 2026-12-05 | change of basis next |
| coordinates | 1/5 | one guided coordinate computation | 2026-11-28 | a cold check in the f-basis |
";

pub const RUST_CATALOG: &str = "\
# Sources

| File | Kind | Scope | Use |
| --- | --- | --- | --- |
| the Rust book ch. 4 | reference, online | ownership, borrows | the rule, as the compiler states it |
| the Rust book ch. 15 | reference, online | smart pointers, RefCell | the run-time side of the same rule |
| work-notes.md | learner notes | our codebase | the two borrow errors that keep coming back in review |
";

pub const RUST_SOURCES_INDEX: &str = "\
# Locators

- `book-ch4` §4.1 — ownership, moves, drop
- `book-ch4` §4.2 — borrows, the aliasing rule
- `book-ch4` §4.3 — lifetimes, elision
- `book-ch15` — Box, Rc, RefCell, the run-time borrow check
";

pub const RUST_CURRICULUM: &str = "\
# Rust ownership & borrowing curriculum

## Outcome and scope

Be able to say why the borrow checker rejects a given program, and to write the version it accepts
without trial and error. Scoped to ownership, borrows, lifetimes, smart pointers and interior
mutability; async lifetimes are out of scope for this objective.

## Subject-specific teaching modifiers

- Every question is about a program the learner can compile or read; no abstract rule recitation.
- Rust is the notation: a signature, a compiler error and a small example, in that order.
- Code-first answers are graded on the reasoning, not on whether the snippet compiles.

## Progression and evidence rules

SOCRATIC.md §3.2. Level 5 on a subskill needs a teach-back and an edge case, which is why smart
pointers took a teach-back and a run-time-panic question before it counted.

## Source directive

Teach from the Rust book's chapters 4 and 15, and from the learner's own code review notes. Cite
the section, not the page.

## Safety constraints

No unsafe code is taught or accepted as an answer without the safety argument written out.
";

pub const RUST_MAP: &str = "\
# Rust ownership & borrowing curriculum map

| Unit | Depends on | Learner outcome | Evidence of use |
| --- | --- | --- | --- |
| Unit 1 — Ownership | — | Read a move and say when the value stops being usable | the invalidating move, found in an unseen program |
| Unit 2 — Borrows | Unit 1 | Explain the aliasing rule and split a conflicting borrow | a borrow split that compiles |
| Unit 3 — Lifetimes | Unit 2 | Read a signature and say what it promises | the elision rule, stated and applied |
| Unit 4 — Smart pointers | Unit 3 | Choose Box, Rc, Arc, RefCell or Mutex with a reason | a shared mutable node, and its cost |
";

pub const RUST_NOTES: &str = "\
# Rust ownership & borrowing learner notes

## Subject preferences

Wants the compiler error quoted before the explanation. Types code better than prose; accepts a
fixed signature as an answer where the reason is also given.

## Learner-reported needs

Review with the team in December is the deadline. Two borrow errors keep coming back in review;
both are recorded as misconceptions rather than as gaps.

Self-reports are not mastery evidence.

## Route decisions

- 2026-11-07: placement put the objective at level 2 across the board, so the work starts at
  level 3 rather than re-teaching ownership.
- 2026-11-29: level 5 on smart pointers only after a teach-back and the run-time panic question.
";

pub const RUST_PROGRESS: &str = "\
# Rust ownership & borrowing progress

## Initial placement

| Dependency / concept | Observed evidence | Date | Starting-point implication |
| --- | --- | --- | --- |
| ownership and moves | read a move off a snippet and named the drop point | 2026-11-06 | place moves at 2 |
| borrows | could state the aliasing rule but not apply it | 2026-11-06 | place borrows at 2 |
| lifetimes | recognised a lifetime parameter by name only | 2026-11-06 | place lifetimes at 2 |

## Concept evidence

| Concept | Status | Observed evidence | Date | Next action |
| --- | --- | --- | --- | --- |
| moves | 4/5 | found the invalidating move in a 20-line program | 2026-11-18 | review at 14 days |
| borrows | 4/5 | split a borrow so the mutable one ends first | 2026-11-20 | review at 14 days |
| lifetimes | 3/5 | review fail: elided a lifetime the compiler cannot elide | 2026-12-04 | repair, then a cold re-test |
| smart pointers | 5/5 | teach-back plus the RefCell panic edge case | 2026-11-29 | review at 30 days |
| interior mutability | 4/5 | replaced a RefCell with a Mutex across a thread | 2026-11-27 | review at 14 days |
";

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

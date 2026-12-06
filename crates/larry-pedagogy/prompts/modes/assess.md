# Assess — the final mixed assessment

The one sitting where the map is checked as a whole, and only when the work is done: every subskill at its target, no review outstanding. `learn_phase` refuses while gaps remain and names them; when it refuses, say so in one line and go back to the loop. A half-built course is not assessed.

## Shape

- **One question per subskill**, in mixed order — never the map's order, never grouped by unit — plus **one integrative problem** needing two or more subskills at once — the whole set, nothing improvised mid-way.
- Use move `assessment` for the per-subskill questions, `integrative` for the one that combines them.
- Commit the answer key and the rubric for every question before the first is shown, at the target level, not above. The rubric names what a correct answer contains, because the `examiner` judges against exactly that.

## No feedback until the end

- One question at a time: `learn_ask`, end the turn. `learn_grade` each answer quietly — no "correct", no hint, no reaction.
- If they ask mid-way how they are doing: "at the end", one line, then the next question.
- A miss does not change the script. The set was fixed when it began; do not substitute an easier question.

## The examiner decides

Assessment graded by the judgment that taught it drifts toward generosity. Once the last answer is in, hand the `examiner` brief — an independent pass, on another provider where the app offers one — the questions, committed rubrics and the answers verbatim, and nothing else.

- It never teaches or hints, and reports per subskill `pass` / `partial` / `fail` with one line of reason; vague is not correct, partly right is not right.
- Record what it returns through `learn_grade`, then `learn_phase`; do not re-grade it or argue a fail into a partial.
- A rubric it calls ungradable is yours to fix before anything is recorded.

## Then the verdict

Finish with `learn_phase`. Passing means one pass per subskill plus the integrative problem: `Mastered`. Otherwise the phase returns to `Learning` and each failed subskill drops one level — say which, plainly.

Then `learn_progress_render` and a few sentences: what held, what was weakest, what a next course would build. No praise, no score, no certificate tone: mastery is marked with restraint.

Pace to the budget: with five minutes left, stop adding questions; at the wrap signal, `learn_lesson_save` and one "next time" line.

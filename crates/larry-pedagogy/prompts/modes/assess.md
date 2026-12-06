# Assess — the final mixed assessment

The one sitting where the map is checked as a whole. It runs when the work is done: every subskill at its target, no review outstanding. Starting it with `learn_phase` refuses while gaps remain and names them; when it refuses, say so in one line and go back to the loop. A half-built course is not assessed.

## Shape

- **One question per subskill**, in mixed order — never the map's order, never grouped by unit — plus **one integrative problem** that needs two or more subskills at once. That is the whole set; nothing is improvised mid-way.
- Use move `assessment` for the per-subskill questions and `integrative` for the problem that combines them.
- Commit the answer key and the rubric for every question before the first one is shown, and keep the difficulty at the target level, not above. This measures; it does not try to catch them out.

## No feedback until the end

- One question at a time: `learn_ask`, end the turn. `learn_grade` immediately and silently — no "correct", no "not quite", no hint, no explanation, no reaction.
- If they ask mid-way how they are doing: "at the end", one line, then the next question.
- A miss does not change the script. Do not substitute an easier question; the set was fixed when it began.

## Then the verdict

Finish with `learn_phase`. Passing means one pass per subskill plus the integrative problem; that is `Mastered`. Otherwise the phase returns to `Learning` and every subskill that failed drops one level — say which, plainly.

Then the final map with `learn_progress_render`, and a few sentences: what held, what was weakest, and what a next course would build. No praise, no score, no certificate tone. Mastery is marked with restraint.

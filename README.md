# Larry Learn

Larry Learn is a Socratic tutor for the desktop, built on [Rune](https://github.com/anomalyco/rune). It is a fork of [OpenCode (Rune)](https://github.com/anomalyco/opencode-rune): the app shell and the OpenCode client are upstream's, and the learning layer (curriculum, skill map, lesson panel, textbook annotations) is Larry's own. The curriculum and the persistent learning files follow [LearnHarness](https://github.com/amosblomqvist/learnharness) by way of [codex-learn](https://github.com/carterj-c/codex-learn), for curriculum-based and objective-based learning.

<img width="256" height="256" alt="Pixel Cat Reading a Book" src="https://github.com/user-attachments/assets/f045c85b-37ba-4d45-81ef-82e58441c282" />

Larry is a Socratic tutor that runs on your own coding agent (Claude Code, Codex, OpenCode). Point it at a folder of course material for a subject (a syllabus, textbook PDFs, notes) and it builds a skill map and a plan, then teaches by asking questions rather than lecturing. Every answer cites the page it came from.

## Screenshots

**Library.** Your subjects, what's due for review, and where you left off.

![Library](docs/screenshots/library-light.png)

**Subject dashboard.** The objective, its skill map, the plan step by step, and the course units.

![Subject dashboard](docs/screenshots/dashboard-dark.png)

**Lesson.** The tutoring session on the left. On the right, the lesson panel shows the skills in play and the plan.

![Lesson panel](docs/screenshots/lesson-light.png)

**Curriculum.** The whole course beside the lesson: units, objectives, the steps of each, and the textbook sections they're anchored to.

![Curriculum](docs/screenshots/curriculum-dark.png)

**Sources.** The materials you provided, indexed, with their catalog. A citation in a reply opens the exact page.

![Sources](docs/screenshots/sources-light.png)

**Textbook.** A full PDF reader ([Darkline](https://github.com/anomalyco/darkline)) in the side panel: scroll the whole book, search it, mark it up. Press a citation, or let Larry point at a passage, and the open book jumps there. Select something to write a note on it or "Ask Larry" about it.

![Textbook with highlights and ink](docs/screenshots/textbook-light.png)

![Annotating in the dark theme](docs/screenshots/viewer-ink-dark.png)

**Question dock.** Larry asks; you predict before you're told.

![Question dock](docs/screenshots/dock-light.png)

<sub>The textbook in these screenshots is Sergei Treil's <a href="https://www.math.brown.edu/streil/papers/LADW/LADW-2014-09.pdf"><i>Linear Algebra Done Wrong</i></a>, which is free to download. It isn't bundled with Larry.</sub>

## Licensing

Larry Learn is a fork of [OpenCode (Rune)](https://github.com/anomalyco/opencode-rune), and its two halves are licensed differently. [NOTICE](NOTICE) has the detail; in short:

| Part | Licence |
| --- | --- |
| The app shell and everything shared with upstream (`apps/*`, `crates/opencode-*`, and the other `crates/*` and `features/*`) | MIT, in [LICENSE](LICENSE), which keeps Anomaly's copyright notice beside this fork's |
| The crates written for Larry Learn (`crates/larry-acp`, `larry-backend`, `larry-codemode`, `larry-kb`, `larry-library`, `larry-mcp`, `larry-pedagogy`) | AGPL-3.0-only, as each of their `Cargo.toml` files says, and the text is in [LICENSE-AGPL](LICENSE-AGPL) |

Because an installed build links those AGPL-3.0-only crates, the build as a whole is covered by AGPL-3.0-only. Bundled third-party software, fonts and dictionaries keep their own licences: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), also shown in Settings › About › Third-party notices.

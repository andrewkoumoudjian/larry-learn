# Security

## IMPORTANT

We do not accept AI generated security reports. We receive a large number of
these and we absolutely do not have the resources to review them all. If you
submit one that will be an automatic ban from the project.

## Threat Model

### Overview

Larry Learn is the native desktop app (`apps/desktop`) in this repository: a
Socratic tutor that reads the user's own course materials into a local library
and teaches from them. It is a fork of OpenCode (Rune). The tutor is an external
Agent Client Protocol agent that the user supplies — OpenCode, Claude Code,
Codex, or any other ACP agent — which the app launches as a child process and
talks to over the protocol. That agent has access to powerful tools of its own,
including shell execution, file operations and web access.

The app also speaks MCP to the agent: a local, per-session MCP server bound to
the loopback interface, which the agent uses for Larry's tools (the knowledge
base, the lesson state, the source library).

### No Sandbox

Larry Learn does **not** sandbox the agent. The permission system exists as a UX
feature to help users stay aware of what actions the agent is taking - it
prompts for confirmation before executing commands, writing files, etc.
However, it is not designed to provide security isolation.

If you need true isolation, run the agent inside a Docker container or VM.

### What Is Local

- **The library.** Textbooks, articles and notes the user adds are copied into
  the app's own data folder and indexed there (PDFium renders page crops,
  `potion-base-8M` provides the embeddings). Nothing in the library leaves the
  machine on its own; the copy that reaches a model is the excerpt the user's
  agent asks for, sent to whichever provider the user configured.
- **The MCP server.** Bound to loopback, for one session, for as long as the app
  runs. Its port and token are chosen per session and reachable only from this
  machine by the agent the app started. A user who exposes that port to a
  network, or runs an agent that forwards it, is outside what it defends.
- **Downloaded engines.** PDFium and the embedding model are downloaded on first
  need from pinned releases, over HTTPS, through the app's own trust store
  (`net-trust`) and checked against pinned SHA-256 digests. A tampered download
  that matched its pin would be a compromise of that upstream, not of this app.

### Out of Scope

| Category                                | Rationale                                                                             |
| --------------------------------------- | ------------------------------------------------------------------------------------- |
| **The ACP agent's own behaviour**       | The agent is a program the user chose and configured; what it does with its tools is its own |
| **Sandbox escapes**                     | The permission system is not a sandbox (see above)                                    |
| **LLM provider data handling**          | Excerpts sent to your configured LLM provider are governed by that provider's policies |
| **MCP server behavior**                 | External MCP servers you configure are outside our trust boundary                     |
| **Malicious config or local plugins**   | Users control their own config and local plugin folders; modifying them is not a bug  |
| **A loopback port you exposed yourself** | The MCP server is local by design; publishing it is the user's decision              |

---

# Reporting Security Issues

We appreciate your efforts to responsibly disclose your findings, and will make
every effort to acknowledge your contributions.

To report a security issue in Larry Learn, please use the GitHub Security
Advisory ["Report a Vulnerability"](https://github.com/andrewkoumoudjian/larry-learn/security/advisories/new)
tab. Code that this fork shares with upstream is also upstream's to fix: report
it to [`anomalyco/opencode-rune`](https://github.com/anomalyco/opencode-rune/security/advisories/new),
and vulnerabilities in the OpenCode agent or CLI itself to
[`anomalyco/opencode`](https://github.com/anomalyco/opencode/security/advisories/new).

The team will send a response indicating the next steps in handling your
report. After the initial reply to your report, the security team will keep you
informed of the progress towards a fix and full announcement, and may ask for
additional information or guidance.

## Escalation

If you do not receive an acknowledgement of your report within 6 business days,
leave a comment on the advisory. For upstream code, Anomaly's own address is
security@anoma.ly.

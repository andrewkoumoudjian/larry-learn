# BACKEND_SEAM — replacing the opencode-server client with an ACP backend

Worker A ("seam"). Read-only research; this file is the only thing written.

Scope: `crates/opencode-servers`, `opencode-runtime`, `opencode-kit`, `opencode-storage`,
`session-view`, `apps/desktop/src/{workspace/servers,session,workspace/windows,dialogs}`,
`features/*`. ACP is the v1 schema at <https://agentclientprotocol.com/protocol/v1/schema.md>
(also published as `schema.json` on the `agentclientprotocol/agent-client-protocol` release
page). Every ACP field name below is quoted from that schema.

The short version, five sentences:

> The app already reads the backend through exactly three types — `Request` (reads), `Write`
> (commands) and `Incoming` (replies plus a stream of `Event { ty, data }` envelopes) — plus one
> raw-path read, `Server::get(path) -> Value`. So the seam is not a new domain model: it is
> `opencode_kit::client::Server` itself, turned into an enum with today's HTTP client as one
> variant and an ACP-backed translator as the other, with `read`/`write`/`connect` keeping their
> signatures so every `Server` call site and every UI component compiles untouched. The translator's whole
> job is to turn ACP `session/update` notifications into the opencode `session.*` events that
> `Transcript::apply_from` already understands, and to answer the handful of `/api/...` paths
> that `boot::First::fetch` and the direct readers ask for, in opencode's JSON shapes. Larry
> persists the sessions, so `session/list`, `session/load` and the `<subject>/sessions/*.jsonl`
> transcript become the only new storage, and diffs, revert, terminal, worktrees, browser and the
> vcs/pty/office endpoints simply leave the surface. Five work packages own disjoint files:
> the `Backend` trait and `Server` enum, the ACP translator, the persistence layer, the picker
> and command catalogs, and the surface pruning plus rebrand.

Decisions I made where the plan left a choice are listed in §6.

---

## 1. Inventory of the opencode-server client

### 1.1 Crates and their jobs

| Path | Crate | What it does for the backend, and where |
| --- | --- | --- |
| `crates/opencode-kit` | `opencode-kit` | **The client.** `client.rs` = the `Server` HTTP client (651 lines); `client/{worker,sse,hub,wire,streams}.rs` = the three threads and their channels; `model/*` = the typed data (Project, Session, Message, Part, Pending, Transcript). ARCHITECTURE.md:67 calls it "Reusable OpenCode HTTP/SSE/WS client … and session/transcript model (free of app-specific concepts)". |
| `crates/opencode-servers` | `opencode-servers` | **Server lifecycle machines**, not HTTP. `lib.rs:1-24` is a table mapping each module to a Desktop `*-machine.ts`: `controllers` (per-server connect/dispose), `health` (probe), `sidecar` (the app's own service), `home`, `home_load`, `resolution`, `tab_load`, `settings`, `registry`, `tabs`. Zero UI, zero storage (ARCHITECTURE.md:73). |
| `crates/opencode-runtime` | `opencode-runtime` | Headless state machines shared with any Rune app: `server_machine`, `server_pool`, `catalog`, `composer_mode`, `draft`, `idle`, `pairing`, `machines/{fork,pages,queue,rewind,send_failed,take_back}`. No HTTP. |
| `crates/opencode-storage` | `opencode-storage` | SQLite (native) / IndexedDB (wasm) persistence and the write-behind draft journal. Caches server data; not a data source. |
| `crates/session-view` | `session-view` | The embeddable timeline. Consumes `opencode_kit::model::{Transcript, Message, Part, Pending}` only — `traits.rs` hosts, `timeline/`, `dock/{permission,question}`, `pickers/`. Never touches HTTP. |
| `apps/desktop/src/workspace/servers` | `opencode-desktop` | Where `Server` values are minted and held: `runtime.rs` (718 lines, the multi-server registry), `sidecar/` (spawning the local service), `registry.rs`, `health.rs`, `pairing.rs`, `half.rs`, `snap.rs`. |
| `apps/desktop/src/session` | `opencode-desktop` | Composer (`composer/`), submit and queue (`inbox/`), SSE application (`events/`), page reads (`pages/`), per-session metadata (`meta/`), timeline adapters (`timeline/`). 18.7k lines. |

`Server` is the whole HTTP surface (`crates/opencode-kit/src/client.rs`):

```rust
#[derive(Clone)]
pub struct Server {
    pub base: String,
    pub(crate) auth: Option<String>,
    pub(crate) media_refs: bool,
    pub(crate) remote_files: bool,
    pub(crate) agent: std::sync::OnceLock<ureq::Agent>,
}
```
— `client.rs:151-161`

### 1.2 HTTP endpoints the app actually calls

Grouped by the thing that calls them. Paths are literal from source; `{}` marks an interpolated
segment. Every one of these is reached through `Server::get` / `get_text` / `get_bytes` /
`write` (`client.rs:266, 349`) unless noted.

**Sessions and transcripts**

| Endpoint | Client site | Purpose |
| --- | --- | --- |
| `GET /api/session?parentID=null&archived=false&order=desc&limit=500` | `worker.rs:38` `SESSION_INDEX_PATH` | the session index for Home and the sidebar |
| `GET /api/session?cursor=&limit=` | `client.rs:596-612` | paging (`Request::Children`) |
| `GET /api/session?parentID={}&order=desc&limit=200` | `client.rs:599` | subagent children |
| `GET /api/session?parentID=null…&search={}` | `features/workspace-tools/src/home_search.rs` | Home search |
| `GET /api/session/{id}` | `worker.rs:649-657` | one session (`Request::Info`, `Request::Lookup`) |
| `GET /api/session/{id}/message?limit=80&order=desc` | `worker.rs:629` | newest page (`Request::Session`) |
| `GET /api/session/{id}/message?limit={}&order=desc` | `pages/worker.rs:130` | page reader |
| `GET /api/session/{id}/message?limit={}&cursor={}` | `pages/worker.rs:129` | history paging |
| `GET /api/session/{id}/message/{message}` | `client.rs`, `features/history` | jump target |
| `GET /api/session/active` | `worker.rs:659` | which sessions run now |
| `POST /api/session` | `client.rs:519-520` | create (`create_session`, `create_session_as`) |
| `PATCH /api/session/{id}` | `client.rs` (`Rename`, `Archive`, `Metadata`) | rename / archive / metadata |
| `DELETE /api/session/{id}` | `client.rs:620` | delete |
| `POST /api/session/{id}/prompt` | `client.rs:416` `post_prepared` | admit a prompt |
| `POST /api/session/{id}/command` | `client.rs:411` | run a slash command |
| `POST /api/session/{id}/agent`, `…/model` | `client.rs:444, 450` | switch before a prompt |
| `POST /api/session/{id}/interrupt[?resume=true]` | `client.rs:475, 488` | stop |
| `POST /api/session/{id}/background` | `client.rs` | unblock a run |
| `POST /api/session/{id}/compact` | `client.rs` `Request::Compact` | compaction |
| `POST /api/session/{id}/fork` | `client.rs` | fork before a message |
| `POST /api/session/{id}/revert/stage`, `/commit`, `DELETE …/revert` | `client.rs` | rewind |
| `POST /api/session/{id}/view` | `client.rs` `Write::View` | read receipt |
| `POST /api/session/{id}/move` | `client.rs` | move between folders |
| `POST /api/session/{id}/shell`, `GET /api/shell/{id}/output` | `client.rs` | composer `!` shell |
| `GET/PATCH/DELETE /api/session/{id}/inbox[/{item}]` | `client.rs` | prompt queue |
| `GET /api/session/{id}/diff[?from=]` | `client.rs` | turn diff |
| `POST /api/session/{id}/permission/{rid}/reply` | `client.rs:459` | permission answer |
| `GET /api/session/{id}/permission` | `client.rs:634` | open permissions |
| `POST /api/session/{id}/form/{fid}/reply`, `DELETE …/form/{fid}` | `client.rs:465` | form (question) answer |
| `GET /api/session/{id}/form`, `GET /api/form` | `client.rs:640` | open forms (session and global) |

**Projects, locations, vcs**

`GET /api/project` (`client.rs:590`), `GET /api/location[?location[directory]=…]`
(`client.rs:583`), `POST /api/location/reload`, `GET /api/project/{id}`,
`GET /api/vcs?location[directory]=`, `GET /api/vcs/status?`, `GET /api/vcs/diff?…&mode={branch,working}`,
`GET /api/vcs/branch?…&search=&limit=50` (`client.rs:575`), `POST /api/worktree`,
`GET /api/worktree?projectID=`, `POST /api/worktree/refresh`, `DELETE`-equivalent forced removal.

**Catalogs the pickers read**

`GET /api/provider`, `GET /api/model`, `GET /api/agent` (7 reads at boot: `boot.rs:259-267`),
`GET /api/config`, `GET /api/command?location[directory]=…` (`features/composer-input/src/slash.rs:486`),
`GET /api/skill`, `GET /api/plugin`, `GET /api/mcp`, `GET /api/integration`,
`GET /api/credential/{id}[/activate]`, `GET /api/experimental/flag` (UI feature flags),
`GET /api/info` (server identity/hostname).

**Files, media, misc**

`GET /api/fs/list`, `GET /api/fs/read/{path}`, `GET /api/fs/find?query=`,
`POST /api/experimental/fs/write`, `GET /api/experimental/fs/watch`,
`GET /api/experimental/media/{hash}`, `GET /api/experimental/artifacts/…`,
`/api/pty/*` and `/api/experimental/persistent-pty/*` (terminal), `/api/experimental/job/*`
(subagent jobs), `/api/experimental/automation/*`, `/api/rpc/{plugin}/{fn}` (plugin host calls),
`/api/experimental/browser/tunnel` (browser engine), `/api/debug/heap-dump`, `/api/pair`.

`GET /api/event` is the SSE stream itself (`sse.rs:229`).

### 1.3 SSE event types the app applies

`GET /api/event` frames are `{ type, data, id?, created?, location? }`; `sse.rs:94-137`
splits `type`/`data`, folds `id` into `data.eventID` (or `executionEventID` for `session.execution.*`),
adds `eventCreated` and `eventLocation`, and drops `server.heartbeat`.

The ones that change state (`apps/desktop/src/session/events/mod.rs`):

| Prefix / event | Applied at | Effect |
| --- | --- | --- |
| `session.text.started/.delta/.ended` | `transcript.rs:419-526` | text parts |
| `session.reasoning.started/.delta/.ended` | `transcript.rs:419-526` | reasoning parts |
| `session.tool.input.started`, `.called`, `.progress`, `.success`, `.failed` | `transcript.rs:527-608` | tool parts |
| `session.step.started/.first-token/.streamed/.ended/.failed` | `transcript.rs:328-418, 609-630` | assistant steps, tokens, cost |
| `session.retry.scheduled` | `transcript.rs:388-392` | retry banner |
| `session.execution.started/succeeded/failed/interrupted` | `events/mod.rs:386-425`, `transcript.rs:394-419` | running set, idle marks |
| `session.compaction.started/.delta/.ended/.failed` | `model/compaction.rs` | compaction rows |
| `session.prompted`, `session.user.message` | `transcript.rs:253-270` | user bubble |
| `session.shell.started/.ended` | `transcript.rs:265-327` | `!` command rows |
| `session.inbox.*` (enqueued/delivered/delivery.changed/removed) | `events/mod.rs:288-291` | queue tray |
| `session.revert.staged/.cleared/.committed` | `events/mod.rs:292-295, 452` | rewind marks |
| `session.created/.renamed/.moved/.archived/.unarchived/.metadata.updated/.deleted` | `events/mod.rs:662-717` | session list |
| `session.permissions` | `events/mod.rs:356-360` | browser grant |
| `session.usage.updated` | `events/mod.rs:301-303` | cost |
| `session.viewed` | `events/mod.rs:426` | read state |
| `permission.asked`, `permission.replied` | `events/mod.rs:430-445` | permission dock |
| `form.created`, `form.replied`, `form.cancelled` | `events/mod.rs:430-445` | question dock |
| `notice.*`, `step.notice`-family | `model/notice.rs` `is_notice_event` | agent/model switches, errors |
| `project.updated/removed/deleted`, `worktree.updated/removed`, `vcs.branch.updated` | `events/mod.rs:363-372` | project list |
| `plugin.updated`, `location.shutdown`, `pty.*`, `persistent-pty.*`, `shell.*`, job events | `events/mod.rs:481-600` | surfaces |

The gate is `Transcript::may_apply` (`transcript.rs:209-241`): only these reach the transcript,
so the adapter's job is bounded to that list.

### 1.4 Rust data types, and where they are decoded

| Type | Definition | Decoded from | Decoder |
| --- | --- | --- | --- |
| `Project { id, name, directory, active, icon }` | `model/mod.rs:51-59` | `GET /api/project` | `parse_projects` `model/parse.rs:12`, `project::parse_project` |
| `SessionInfo { id, parent, project, title, directory, updated, model, cost, idle, viewed, busy, agent, created, outcome, revert, archived, metadata, browser }` | `model/mod.rs:181-213` | `GET /api/session…` | `parse_session` `model/parse.rs:17-37` |
| `Message::{User, Assistant, Note, Compaction, Notice}` | `model/mod.rs:321-336` | `/message` pages | `parse_message` `model/parse.rs:99-163` |
| `Assistant { id, completed, parts, text_phases, cost, tokens, error, failure, retry, created, first_token, streamed, model, agent, changed }` | `model/mod.rs:490-528` | assistant message | `parse_message` `model/parse.rs:120-163` |
| `Part::{Text, Reasoning, Tool}` | `model/mod.rs:262-272` | `content[]` of a message | `parse_part` `model/parse.rs:70-96` |
| `ToolStatus::{Pending, Running, Completed, Error}` | `model/mod.rs:254-260` | `state.status` | `tool_status` `model/parse.rs:61-68` |
| `Pending::{Permission, Form}` | `model/pending.rs:7-27` | `permission.asked` / `form.created` / `GET …/permission` / `GET …/form` | `parse_permission` `pending.rs:78-98`, `parse_form` `pending.rs:101-150` |
| `Field { key, title, description, kind, options, custom, required, min_items, max_items }`, `FieldKind::{Text, Number, Boolean, Multi}` | `model/pending.rs:48-76` | a form's `fields[]` | `parse_form` `pending.rs:101-150` |
| `Model { key, id, provider, group, name, variants, hidden, free, latest, inputs, tools, speed }` | `model/catalog.rs:5-28` | `GET /api/provider`, `GET /api/model` | `session-view/src/pickers/cache.rs`, `features/connect/src/catalog.rs` |
| `ModelRef { id, provider, variant }` | `model/mod.rs:129-133` | `model` on a session/message | `ModelRef::parse` `model/mod.rs:136-142` |
| Agent (picker row) | `session-view/src/pickers/mod.rs:201,302,375` | `GET /api/agent` → `{ name, description, model, mode }` | `pickers::cache` |
| Command (slash) | `features/composer-input/src/slash.rs:278` | `GET /api/command` → `{ data: [{ name, description }] }` | `slash.rs:486` |
| Todo | `features/timeline-extras/src/todos.rs:27-30` | **not an endpoint**: the `input.todos[]` of the newest completed `todowrite` tool part | `session_todos` `todos.rs:77`, `parse` `todos.rs:99-116` |
| `Transcript { session, messages }` | `model/transcript.rs:20-23` | assembled from pages + events | `apply_from` `transcript.rs:246` |

`Transcript::apply_from` is the single reducer everything lands in (776-line file, one `match`):

```rust
"session.text.delta" | "session.reasoning.delta" => {
    let (msg_at, a) = self.assistant_at(&mid)?;
    let delta = d["delta"].as_str().unwrap_or("");
```
— `model/transcript.rs:440-443`

---

## 2. Data flow, hop by hop

### 2.1 Enter in the composer → tokens in the timeline

1. **Key → submit.** The composer's editor calls `App::submit_mode` — `session/inbox/send.rs:39`.
   The mode is `Default | Alternate | QueueFirst | InPlace` (`send.rs:11-22`).
2. **Prompt is built.** `send_prompt` (`send.rs:103`) assembles mentions, path attachments,
   quotes, a client message id, the picked agent and model, then
   ```rust
   let prompt = Prompt { id: Some(opencode_kit::client::message_id()), text, files, …, agent, model };
   ```
   — `send.rs:150-172`. A slash command becomes `prompt.command` and leaves by
   `send_command` (`send.rs:183`).
3. **Local echo, then the wire.** The user bubble is shown immediately
   (`note_pick`, `echo_mentions`, `send.rs:243-247`); `self.write(w)` / `enqueue_prompt`
   hands the `Write` over (`send.rs:378`, `send_failed/mod.rs:240`).
4. **`Write` crosses into the writer lane.** `App::offer` (`send.rs:399`) sends on
   `Source::Live { writes: Some(tx) }`:
   ```rust
   Source::Live { writes: Some(tx), .. } => { let sent = tx.send(w).is_ok(); … }
   ```
   — `send.rs:407-410`. `Source` is `app.rs:33-37`.
5. **Writer thread → HTTP.** `worker.rs` runs one lane per session, `WriteLane::Session`
   (`wire.rs:248-251`), calling `Server::send_prepared` → `apply_choice` (agent then model) →
   `post_prepared` → `POST /api/session/{id}/prompt` (`client.rs:392-440`). A command posts
   `/command` instead (`client.rs:411`).
6. **Server admits, and says so over SSE.** `POST` answers `{ data: { id } }`;
   `write_bytes` refuses anything else (`client.rs:356-386`). Then
   `session.user.message` / `session.prompted` arrive on `/api/event`.
7. **SSE → channel.** `Server::events` reads frames (`sse.rs:229`), `parse_payload` builds
   `Incoming::Event { ty, data }` (`sse.rs:94`), and the `EventHub` fans it to every window's
   channel (`hub.rs:60-120`).
8. **Frame → transcript.** `tick::poll_stream` → `incoming::poll` (`incoming.rs:13`) →
   `windows::peer::heard` (`peer.rs:639`) → `App::apply_shared` (`events/mod.rs:141`) →
   `Transcript::apply_from` (`transcript.rs:246`). The user bubble is the
   `"session.prompted" | "session.user.message"` arm (`transcript.rs:253-270`).
9. **Steps and tokens.** `session.step.started` creates the `Assistant` (`transcript.rs:328`),
   `session.text.started` pushes a `Part::Text` (`transcript.rs:419`), and each
   `session.text.delta` appends (`transcript.rs:440-482`). `part_gen` bumps on every write
   (`model/mod.rs:384-394`) so only the changed row re-renders.
10. **Row → pixels.** `react`/`react_live` (`events/mod.rs:481, 171`) set `done.transcript`,
    `App::react_with` returns `changed`, the frame redraws the tail with `TAIL_CHANGE`
    (`events/mod.rs:44-56`).

### 2.2 Permission round trip

1. Agent (today: the server) emits `permission.asked` with the full request body.
2. `apply_status` parses it into `Pending::Permission` and stores it in `App::pending`:
   ```rust
   "permission.asked" | "form.created" => { let parsed = … parse_permission(data) …; self.add_pending(p) }
   ```
   — `events/mod.rs:430-435`. Notification and sidebar age are recorded in `status_landed`
   (`events/mod.rs:625-630`).
3. The dock reads `App::pending` through `DockHost::dock_pending`
   (`shell/view/composer.rs:119`) → `session_view::dock::permission::asked`
   (`crates/session-view/src/dock/permission.rs:213`) → `permission_asked`
   (`features/timeline-extras/src/permission/mod.rs:139`).
4. Buttons: Deny / Always allow / Allow once, decisions `"reject"`, `"always"`, `"once"`
   (`dock/permission.rs:345-348`).
5. Click → `reply_permission` (`permission/mod.rs:154`) → a small reply machine
   (`permission_step`, `permission/mod.rs:315`) → `host.write(Write::Permission { … })`
   (`permission/mod.rs:158`) → `App::offer` (`send.rs:399`).
6. Control lane (`WriteLane::Control`, `wire.rs:248`) → `Server::reply_permission`
   → `POST /api/session/{id}/permission/{rid}/reply` (`client.rs:459-463`).
7. `permission.replied` arrives; `apply_status` prunes `App::pending`, `App::requests`, the
   read-epoch bookkeeping and the notification (`events/mod.rs:436-444`), and
   `status_landed` forgets the dock entry (`events/mod.rs:631-637`).
8. If the run ends first, `reread_requests` re-reads `GET …/permission`
   (`events/mod.rs:419`), because an interrupted tool drops its request without emitting
   `permission.replied`.

### 2.3 Question (form) round trip

The question tool is modelled as a **form**, not a permission: `Pending::Form { id, session,
directory, title, fields }` (`model/pending.rs:21-27`). Same machinery as §2.2, different dock.

1. `form.created` (or `GET /api/form` for a global elicitation) → `parse_form`
   (`pending.rs:101`) → `Pending::Form` → `App::pending` (`events/mod.rs:430-435`).
2. The question dock asks `DockHost::dock_pending` for a `Pending::Form` with fields:
   ```rust
   s.dock_pending(id).into_iter().find_map(|p| match p {
       Pending::Form { id, fields, .. } if !fields.is_empty() => Some(Form { id, fields }),
   ```
   — `dock/question/mod.rs:281-292`.
3. `FieldKind` drives the widget: `Text` (with `options` and `custom`), `Number`, `Boolean`,
   `Multi` with `min_items`/`max_items` (`pending.rs:48-76`, parsed at `pending.rs:119-143`).
   Multi-choice with a `custom` free-text option is exactly the LearnHarness shape.
4. Submit → `send_form` (`permission/mod.rs:172`) → `Write::Form { … answer … }`
   (`permission/mod.rs:373`) → `Server::reply_form` → `POST …/form/{id}/reply`
   (`client.rs:465-468`). Cancel → `DELETE …/form/{id}` (`client.rs:471`).
5. `form.replied` / `form.cancelled` prunes `App::pending` and forgets the dock
   (`events/mod.rs:436-444, 631-637`).

### 2.4 Session list and project list

**Boot has its own seven reads, before any channel exists** — this matters for the seam:
```rust
const FIRST_READS: [&str; 7] = [
    "/api/project", SESSION_INDEX_PATH, "/api/model", "/api/agent", "/api/provider",
    "/api/session/active", "/api/config",
];
```
— `workspace/lifecycle/launch/boot.rs:259-267`; executed in parallel by `First::fetch`
(`boot.rs:288-318`), consumed by `apply_first`. The two lists then stay current two ways:

*Sessions.* `Request::Sessions` → `worker.rs:633` → `GET /api/session?parentID=null…`
(`SESSION_INDEX_PATH`, `worker.rs:38`) → `Incoming::Sessions(Vec<SessionInfo>)` →
`incoming.rs:206-222` → `sessions_listed` (`workspace/search/recent_page.rs:162`) →
`sort_projects`. Re-asked on reconnect (`resync_shared`, `session/meta/open.rs:169-171`).
Live updates come from `session.created/.archived/.deleted/.renamed/.moved`
(`events/mod.rs:662-717`).

*Projects.* `Request::Projects` (`workspace/projects.rs:276`) → `worker.rs:637` →
`GET /api/project` → `Incoming::Projects` → `*s.projects = projects` (`incoming.rs:426-431`).
Adding a folder is `Write::OpenProject` → `Server::open_project` = `GET /api/location` then
`GET /api/project` (`client.rs:583-618`), answered as `Incoming::ProjectOpened`.

*One session opening* reads four things at once (`session/meta/open.rs:142-156`):
`Request::Session` (newest page, 80 messages), `Request::Inbox`, `list_children`
(`Request::Children`), and `read_open_requests` (`Request::Pending`). Pages after that are
read by `session/pages/worker.rs:125-131`, merged by `Transcript::merge_from`
(`transcript.rs:129-208`) with the "keep what streamed" rules for text and reasoning.

### 2.5 Model, agent and command pickers

**Model.** `features/connect/src/catalog.rs` and `picker_reads.rs` fetch `/api/provider` and
`/api/model` into `session_view::pickers::Catalog` (`crates/session-view/src/pickers/cache.rs`),
keyed by `Model::key = "provider:id"` (`model/mod.rs:145-147`). The composer shows the current
selection from `SessionInfo.model` (`picker_running`,
`apps/desktop/src/session/composer/pickers/mod.rs:39-43`). A pick is written into the next
`Prompt.model` and applied server-side by `POST …/model` (`client.rs:450`), or carried by
`create_session_as` for a session's first turn (`client.rs:505-517`).

**Agent.** Same path, `/api/agent`; each agent's configured model is `pickers/mod.rs:201`. The
picked agent rides `Prompt.agent` → `POST …/agent` (`client.rs:444`). `SessionInfo.agent` shows
it, and the reply footer reads `Assistant.agent` (`model/mod.rs:522`).

**Command.** `GET /api/command?location[directory]=…` (`features/composer-input/src/slash.rs:486`)
feeds the `/` menu; submission posts `/api/session/{id}/command` instead of `/prompt`
(`client.rs:411`). The command list is cached per `(ServerKey, directory)` and invalidated by
`command.updated` (`slash.rs:63-73, 193-215`).

Note for the seam: these three fetchers do **not** go through `Request` — they call
`Server::get` directly on a cloned `Server` handed to the feature crate
(`slash_live_server`, `session/composer/slash.rs:48-53`; `features/connect/src/catalog.rs:234`).
That is the reason the seam must live on `Server` rather than on the channel protocol.

---

## 3. The seam

### 3.1 What the boundary is today

```
            composer / docks / timeline / pickers / home   (session-view, features/*)
                              │  reads typed data only
        ┌─────────────────────┴──────────────────────┐
        │  App fields: sessions, projects, transcripts, pending, running
        └─────────────────────┬──────────────────────┘
     apply_shared / apply_from │                    ▲ App::write / App::offer
        ┌─────────────────────┴──────────┐   ┌─────┴──────────────────────┐
        │ Receiver<Incoming>             │   │ Sender<Write>              │
        └─────────────────────▲──────────┘   └─────┬──────────────────────┘
                              │ EventHub (per Server)                    │ write lane
        ┌─────────────────────┴───────────────────────────────────────┴──┐
        │  opencode_kit::client::Server   (get / get_text / write / send)│
        └───────────────────────────────┬────────────────────────────────┘
                                        │ HTTP + SSE
                                   opencode server
```

Three types and one method carry everything:

```rust
pub fn connect(server: Server, wake: Waker)
    -> (Sender<Request>, Sender<Write>, Receiver<Incoming>)   // worker.rs:184
pub fn get(&self, path: &str) -> Result<Value, WireError>     // client.rs:266
pub fn write(&self, method: &'static str, path: &str, body: Option<Value>) -> Result<Value, WireError> // client.rs:349
```

`Source::Live { server, requests, writes, allow_send }` (`app.rs:33-37`) is the app's handle on
all of it, and `EventHub::start(server, idle)` (`hub.rs:60`) is the per-server stream.

### 3.2 Recommendation: make `Server` an enum of backends

Do **not** invent a new domain model, and do **not** rewrite the call sites. Instead:

```rust
// crates/opencode-kit/src/client/backend.rs  (new, ~120 lines)
/// Everything the app needs from an agent backend: one raw read, one raw write, and a stream.
pub trait Backend: std::fmt::Debug {
    /// `GET path`'s JSON in OpenCode's shape (`/api/session`, `/api/project`, `/api/agent`, …).
    fn read(&self, path: &str) -> Result<serde_json::Value, WireError>;
    /// `method path [body]`, in OpenCode's shape. Empty answers are `Value::Null`.
    fn write(&self, method: &'static str, path: &str, body: Option<serde_json::Value>)
        -> Result<serde_json::Value, WireError>;
    /// The read lane's answers.
    fn requests(&self) -> Sender<Request>;
    /// The write lane's lane.
    fn writes(&self) -> Sender<Write>;
    /// Every event and reply from now on, woken once per batch.
    fn subscribe(&self, wake: Waker) -> Receiver<Incoming>;
    /// Identity: `http://127.0.0.1:4096`, or `acp:opencode:7f3a`.
    fn base(&self) -> &str;
}
```

`Server` keeps every method it has and delegates:

```rust
#[derive(Clone)]
pub struct Server {
    pub base: String,
    backend: std::sync::Arc<dyn Backend>,
}
impl Server {
    pub fn get(&self, path: &str) -> Result<Value, WireError> { self.backend.read(path) }
    pub fn write(&self, m: &'static str, path: &str, body: Option<Value>) -> Result<Value, WireError> {
        self.backend.write(m, path, body)
    }
    // send / send_prepared / pending / projects / children / … keep their bodies,
    // built on get + write exactly as today (client.rs:392-650).
}
```

Why this is the smallest boundary:

- **No call site changes.** `Server::get`, `get_text`, `write`, `send`, `projects`,
  `pending_permissions`, `create_session`, `interrupt`, `base`, `is_local` keep their
  signatures. The 37 direct `get`/`get_text`/`get_bytes` sites in `apps/desktop` and `features/*` compile untouched —
  they simply start asking the ACP backend instead of a socket.
- **The three threads' contracts stay.** `connect()` becomes
  “ask the backend for its two senders and its receiver” (`worker.rs:184-204`), so `EventHub`,
  the write lanes (`wire.rs:242-251`) and `peer::join` (`peer.rs:454-500`) need no change.
- **The reducer stays.** ACP is translated *into* `session.*` events (§3.4), so
  `apply_shared`/`apply_from`/`may_apply` are untouched. This is not speculative: the fixture
  backend already drives the whole UI this way — `Source::Fixture` (`app.rs:35`) plays
  `session.text.delta`-shaped JSON from a script (`app.rs:340-390`, `tick.rs:97-129`,
  `send.rs:262-300`).
- **Multi-server still works.** An ACP agent subprocess is just another `Listed { key, server }`
  (`servers/runtime.rs:39-52`), so one agent per subject is one backend per subject, and
  `ServerKey` identity, health, tabs and parking all keep working.

`Backend::Acp` is `#[cfg(not(target_arch = "wasm32"))]` — a subprocess cannot exist in the
browser build. `apps/web` keeps compiling because the enum simply has one variant there.

The concrete ACP implementation lives in the app, not in `opencode-kit`:

```
apps/desktop/src/workspace/backend/          (new folder, ~5 files)
  machine.rs   — the explicit state machine: Idle → Spawning → Initializing → Ready →
                 Prompting → Ready … → Failed | Closed
  agent.rs     — the Backend impl: holds AcpClient + SessionStore + Receiver<AcpEvent>
  translate.rs — SessionUpdate → Vec<(ty, data)>; PermissionRequest → Pending
  read.rs      — the path router (§3.3)
  write.rs     — Request/Write → AcpClient calls
```
Dependency direction stays downward: `apps/desktop → larry-acp` and
`apps/desktop → opencode-kit`; `larry-acp` never learns about opencode types. The one
cross-owner edit is a single line in `apps/desktop/Cargo.toml` next to
`opencode-kit = { path = "../../crates/opencode-kit" }` (`apps/desktop/Cargo.toml:77`):
`larry-acp = { path = "../../crates/larry-acp" }`. No root `Cargo.toml` change (PLAN §5).

### 3.3 The `read` router: what the ACP backend must answer

`boot::First::fetch` and the direct readers ask for paths, so the backend needs a `match`. This
table is the whole of it for a working Learn session (session listing, timeline, docks,
pickers, files). "Store" = `larry-library`/`larry-acp` on-disk state (§3.5).

| Path | Answers from |
| --- | --- |
| `/api/project` | the subject list: one project per `<library>/<subject-slug>` |
| `/api/location?location[directory]=` | directory → `{ directory, projectID }` |
| `/api/session` (any query) | `SessionStore` index, filtered by `parentID`/`archived`/`search` |
| `/api/session/{id}` | `SessionStore` entry |
| `/api/session/{id}/message?limit=&order=&cursor=` | `SessionStore` transcript pages |
| `/api/session/active` | the sessions whose `State` is `Prompting` |
| `/api/session/{id}/permission`, `/form` | in-memory pending map (ACP requests are only in flight) |
| `/api/agent` | `SessionModeState.availableModes` (§3.4), or `larry-pedagogy`'s six modes |
| `/api/model` | `SessionConfigOption` `select`/`boolean` options with a model category, else `[]` |
| `/api/provider` | the provider registry from `larry-acp::providers` |
| `/api/command` | the latest `available_commands_update` (§3.4) |
| `/api/config` | a fixed document (the model/agent defaults the app reads) |
| `/api/experimental/flag` | `{ data: {} }` — every UI flag off |
| `/api/info` | `{ data: { name, version, pid } }` from `InitializeOutcome.agent_info` |
| `/api/fs/list`, `/api/fs/read/{p}`, `/api/fs/find` | the local filesystem, confined to `<subject>` |
| `/api/skill` | `[]` |
| everything else | `WireError::new(m, path, WireKind::Unsupported)` — the panels that read them are hidden in §5 |

The `Unsupported` kind does not exist yet; add it to `WireKind` (`crates/opencode-kit/src/wire_error.rs`)
so those reads fail *quietly and typed* instead of looking like a network error.

### 3.4 ACP → existing types, field by field

Each row is “ACP notification → the opencode event the adapter emits”. Emitting means
`Incoming::Event { ty, data }` on the subscriber channel; `data` must satisfy the arm named in
§1.3. Ids: ACP `sessionId` → `data.sessionID` (one ACP session per app session);
`ToolCall.toolCallId` → `data.id`; `messageId` → `data.assistantMessageID` (synthesise
`msg_<n>` when the agent sends none — it is `null`-able in the schema); a per-session
`ordinal` counter reproduces the text/reasoning ordinal the reducer pairs parts by (`slot`
`transcript.rs:647-661`, `stream_ordinal` `transcript.rs:718-724`).

| ACP (`session/update` variant) | Fields used | Emitted event(s) | Lands in |
| --- | --- | --- | --- |
| `user_message_chunk` | `content` (`ContentBlock::Text`), `messageId` | `session.user.message` | user bubble, `transcript.rs:253` |
| `agent_message_chunk` | `content`, `messageId` | first chunk per message: `session.step.started` + `session.text.started`; each chunk: `session.text.delta { delta }`; on `messageId` change: `session.text.ended` | `Part::Text`, `transcript.rs:440` |
| `agent_thought_chunk` | `content`, `messageId` | `session.reasoning.started` / `session.reasoning.delta` / `session.reasoning.ended` | `Part::Reasoning { started, completed }`, `transcript.rs:419-526` |
| `tool_call` | `toolCallId`, `title`, `kind`, `status`, `content[]`, `locations[]`, `rawInput`, `rawOutput`, `name` | `session.tool.input.started` (pending) or `session.tool.called` (in_progress) with `{ id, name, input: rawInput }` | `Part::Tool`, `transcript.rs:527` |
| `tool_call_update` | same, every field nullable (omitted = unchanged) | `status: in_progress` → `session.tool.progress`; `completed` → `session.tool.success` with `content` as `metadata`/files; `failed` → `session.tool.failed` with `error` | `transcript.rs:584-608` |
| `plan` | `entries[] { content, priority, status }` | a synthetic completed `todowrite` call: `session.tool.called` + `session.tool.success { id, name: "todowrite", input: { todos: [{ content, status }] } }` | todo pill, `todos.rs:77-116` |
| `plan_update` / `plan_removed` | `plan.items.entries[]` / `planId` | same as `plan`; `plan_removed` emits an empty `todos` array | todo pill |
| `available_commands_update` | `availableCommands[] { name, description, input.hint }` | in-process catalog only: answers `/api/command`; also `command.updated` to invalidate `slash.rs:193` | `/` menu |
| `current_mode_update` | `currentModeId` | `session.updated`-shaped patch: answers `/api/agent` current, invalidates the agent picker | agent picker |
| `config_option_update` | `configOptions[]` (full set) | in-process catalog: answers `/api/model`; `config.updated` to invalidate | model picker + effort |
| `session_info_update` | `title`, `_meta` | `session.renamed` | session list/title |
| `usage_update` | `used`, `size`, `cost` | `session.usage.updated { cost }` | header ring, `events/mod.rs:301-303` |
| `notice` | `title`, `description`, `severity` | `notice.shown`-family (`model/notice.rs`) | transcript notice row |
| `compaction_update` | `status`, `summary` | `session.compaction.started/.delta/.ended` | `model/compaction.rs` |
| `agent_message_chunk` after a stop | — | `session.execution.interrupted` | run end |

**Prompt turn.** `session/prompt` blocks until `PromptResponse.stopReason`:

| `StopReason` | Emitted |
| --- | --- |
| `end_turn` | `session.step.ended` then `session.execution.succeeded` |
| `max_tokens`, `max_turn_requests` | `session.step.failed` (`error.message` from the reason) then `…succeeded` |
| `refusal` | `session.step.failed` + a `notice` |
| `cancelled` | `session.execution.interrupted { reason: "user" }` |

**Permission** (`session/request_permission`, a *client* method the agent calls):

| ACP | `Pending::Permission` |
| --- | --- |
| `toolCall.title` | `message` |
| `toolCall.kind` (`read`/`edit`/`delete`/`move`/`search`/`execute`/`think`/`fetch`/`switch_mode`/`other`) | `action` |
| `toolCall.locations[].path` | `resources` |
| `toolCall.rawInput` | `input` (the existing parser already renders `metadata.input` as `k: v` lines, `pending.rs:89-95`) |
| `options` containing kind `allow_always` | `can_save` |
| always | `required: true` |
| `sessionId` | `session` |

The reply is the inverse: dock `"once"` → the option whose `kind` is `allow_once`; `"always"` →
`allow_always`; `"reject"` → `reject_once` (falling back to `reject_always`); a cancelled turn →
`RequestPermissionOutcome::Cancelled`. **One UI caveat:** the dock renders exactly three
buttons (`dock/permission.rs:345-348`) while ACP may offer a different set. Either hide a button
whose kind the agent did not offer (a ~10-line change in that one file) or fold the nearest
kind. §4 assigns this to WP-D.

**Question / elicitation.** Two sources land in the same dock: ACP `elicitation/create` (client
method, `ElicitationSchema` → `Field`s of `FieldKind::{Text, Multi, Boolean, Number}`), and
Larry's own MCP `learn_ask` (`crates/larry-mcp/src/ask.rs`). Both synthesise
`form.created { id, title, fields, sessionID }` so nothing in the dock changes. The answer
completes the blocked call.

**Session lifecycle.**

| App need | ACP |
| --- | --- |
| create | `session/new { cwd, mcpServers }` → `NewSessionResponse { sessionId, modes, configOptions }` |
| reopen | `session/load { sessionId, cwd, mcpServers }` when `agentCapabilities.loadSession`; else `session/new` + replay `<subject>/sessions/<id>.jsonl` as the first prompt preamble |
| interrupt | `session/cancel { sessionId }` (a notification), then the turn answers `cancelled` |
| agent/mode switch | `session/set_mode { sessionId, modeId }` |
| model/effort switch | `session/set_config_option { sessionId, configId, value|value_id }` → new `configOptions` |
| delete | `session/delete { sessionId }` when `sessionCapabilities.delete`, else store-only |
| close | `session/close` when advertised; else process teardown on last tab |
| list | `session/list { cwd }` → `SessionInfo[]` when `sessionCapabilities.list`, else the store |

**MCP and cwd.** `session/new.mcpServers` takes `McpServer::Stdio { name, command, args, env }`
or `::{Http, Sse} { name, url, headers }`, so the `larry` MCP server is
```rust
McpServer::Stdio { name: "larry".into(), command, args, env: vec![] }
```
and `cwd` is the subject directory — which is also why "one subject = one directory = one
session" holds.

**What the adapter must *not* do.** It must not emit `session.text.delta` for a message the
transcript has not seen started (`transcript.rs:449-461` silently drops orphan deltas); it must
not reuse a `toolCallId` across turns; and it must emit exactly one terminal
`session.execution.*` per turn, because `App::running` and the stop machinery key on it
(`events/mod.rs:386-425`).

### 3.5 What has no ACP equivalent, and how each degrades

| Lost | Why it cannot be mapped | Degradation |
| --- | --- | --- |
| **Server-side session listing** | `session/list` exists in ACP v1 but is optional (`SessionCapabilities.list`) and many agents omit it | Larry persists `<subject>/sessions/<id>.jsonl` (PLAN §3) and answers `/api/session` from it; `session/list` is used only to enrich (titles, `updatedAt`). |
| **Transcript replay on reopen** | `session/load` is optional (`AgentCapabilities.loadSession`); no agent replays a transcript as `session/*` events | The store's jsonl is the source of truth for the timeline (it is written from the same `Incoming::Event`s the timeline applied, so it round-trips); on reopen the app reads pages from the store, then `session/load` (or a preamble prompt) re-establishes context in the agent. |
| **Diffs and revert** | ACP has `ToolCallContent::Diff { path, oldText, newText }` per tool call, but no session snapshot, no `revert/stage/commit`, no `turn_diff` | `TurnDiff`/`rewind` panels are hidden (§5). `ToolCallContent::Diff` still gives per-edit diffs, which keep the *tool row's* diff view alive. Revert becomes "fork + replay" or is dropped; `SessionInfo.revert` stays `None`. |
| **VCS status/branch/diff** | no ACP method | `/api/vcs/*` answers `Unsupported`; `vcs.branch.updated` is never emitted; the location card and review panel hide (§5). |
| **Inbox / prompt queue** | no ACP concept; a turn is a single in-flight `session/prompt` | Larry keeps its own queue in memory (`session/inbox`) and serialises turns; `session.inbox.*` events are synthesised by Larry, not the agent. `PATCH …/inbox/{item}` (steer/queue flip) becomes store-only. |
| **Shell (`!`) commands** | ACP `terminal/*` is the agent calling *the client*, not the user running a command | Larry runs it locally and synthesises `session.shell.started/.ended` (they are plain transcript rows: `transcript.rs:265-327`). |
| **Compaction control** | ACP v1 has `compaction_update` (reporting) but no request | `Write::Compact` becomes a no-op prompt ("summarise the conversation"); the pill hides. |
| **Fork / archive / metadata** | no ACP method | store-only: Larry allocates the new session id itself and copies the jsonl prefix. `session.archived` stays Larry-side. |
| **Subagent sessions** | ACP v1 has `subagent_update` + `session_message` behind the `subagents` client capability | Map `SubagentUpdate` → `session.created { parentID }` + `session.tool.progress` on the spawning call, so the subagent card and chips keep working; where the agent lacks the capability, the call is just a tool call. |
| **Token/cost accounting** | `usage_update { used, size, cost? }` only, per session | `Assistant.tokens`/`cost` become coarse (session-level, attributed to the last step). Context-window ring keeps working; per-step cost shows as 0. |
| **Permissions "always" persistence** | `allow_always` is per agent process; agents forget on respawn | The adapter remembers `(toolName, path-glob)` for the process lifetime and auto-answers matching requests. |
| **Connect / provider auth** | ACP has `authenticate { methodId }` + `AuthMethod` (`Agent`/`Terminal`), advertised by `initialize` | The connect dialog (features/connect) is replaced by a per-provider "sign in" that calls `authenticate`, or a terminal hand-off for `AuthMethodTerminal`. Hides a lot of `features/connect` (§5). |

---

## 4. Work packages

> **Relocated (orchestrator, 2026-12-05):** WP-B and WP-C live in `crates/larry-backend`
> (`machine`, `translate`, `pending`, `read`, `write`, `agent` → WP-B; `store/` → WP-C), not in
> `apps/desktop/src/workspace/backend/` or `larry-library/src/sessions.rs`, so they build without
> the desktop app. `apps/desktop` later gains one dependency line (`larry-backend`) and constructs
> `AcpAgent` from its server registry. The `SessionStore` trait is defined in `larry-backend/src/read.rs`.

Five packages, disjoint file ownership, independently buildable. None of them touches the root
`Cargo.toml`. Ordering: A first (it is the trait everyone compiles against), B and C in
parallel after A, D after B, E can start immediately.

Verification is **always**: build, then a headless PNG. The idioms are
`cargo run -p opencode-desktop -- --fixture <file> --snap out.png` (`app.rs:294`,
`app.rs:340-390`) and the story form `--playground '<Story>' --variant <V> --snap out.png`
(`session/composer/quote/card_stories.rs:5`; `--snap` itself is a Rune harness flag, cf.
`session-view/src/story.rs:196`, `shell/diag/tab_profile.rs:2`). Per PLAN §5, only the worker
that owns the desktop build compiles `opencode-desktop`, so only one package builds; the rest
gate on `CARGO_TARGET_DIR=target/<crate> cargo check -p <their crate>`.

### WP-A — `Backend` trait, `Server` enum, channel rewiring

**Owns:** `crates/opencode-kit/src/client/{backend.rs (new),http.rs,worker.rs,hub.rs,streams.rs,wire.rs}`,
`crates/opencode-kit/src/client.rs`, `crates/opencode-kit/src/wire_error.rs`,
`crates/opencode-kit/src/client/sse.rs`.

**Work.** Add `Backend` (§3.2) and `HttpBackend` (today's `Server` body verbatim: `base`,
`auth`, `media_refs`, `remote_files`, `agent`, `exchange`, `get_json`, `write_raw`, `events`);
turn `Server` into `{ base, backend: Arc<dyn Backend> }` with every existing method delegating;
`connect`/`connect_with_idle` (`worker.rs:184-204`) dispatch to `backend.requests()/writes()/subscribe()`;
`EventHub::start` (`hub.rs:60`) takes a `Server` and calls `subscribe` instead of spawning
`read_events` directly; `is_local`/`reachable`/`addr` become `HttpBackend`-only.

**Entry points.** `Server::get`, `Server::write`, `connect`, `EventHub::start`.

**Risks.** (1) `Server::base` is read as a URL by `is_local` (`client.rs:257-264`),
`http::loopback`, `net_trust::agent_config_for` and `streams::verify` — all must move behind the
HTTP variant or they will mis-parse `acp:` identities. (2) `Server` is `Clone` + `Debug`
(hand-written at `client.rs:162-166`); a `dyn Backend` needs `Debug` in the trait object.
(3) wasm32: `Backend::Acp` must be `#[cfg]`-excluded or `apps/web` breaks
(`pwsh scripts/web.ps1 -Check` is the guard). (4) 16 `Server::new/anonymous` sites
(`boot.rs:240,378`, `servers/runtime.rs:315,550,551`, `sidecar/mod.rs:186`, …) must keep
compiling — keep both constructors as HTTP.

**Verify headlessly.** `--fixture` snapshot of Home and a session must be byte-comparable to a
pre-change snapshot (the fixture path never reads from a server); then a live
`--live --snap` against a real opencode server for the timeline.

### WP-B — the ACP translator

**Owns:** `apps/desktop/src/workspace/backend/{mod.rs,machine.rs,agent.rs,translate.rs,read.rs,write.rs}` (new),
`apps/desktop/src/workspace/mod.rs`, `apps/desktop/Cargo.toml` (one dependency line).

**Work.** Implement `Backend` over `larry_acp::AcpClient` + its `Receiver<AcpEvent>`: the surface is
`spawn` / `initialize` / `new_session` / `load_session` / `prompt` / `cancel` / `set_mode` /
`set_config_option` / `respond_permission` / `shutdown` (`crates/larry-acp/src/client.rs:97-342`),
re-exported at `crates/larry-acp/src/lib.rs:88-101`. One pump thread per agent: drain `AcpEvent`s, run them
through `translate.rs`, push `Incoming`s onto the subscriber fan-out (mirror
`hub.rs:23-48`). `read.rs` is the §3.3 router. `write.rs` maps `Write` variants to
`AcpClient::prompt` / `respond_permission` / `cancel` / `set_mode` / `set_config_option`.
`machine.rs` is the explicit state machine AGENTS.md requires: one `enum State`, one
`step(&mut State, Event) -> Effects`.

**Entry points.** `Backend::read`, `Backend::write`, `Backend::subscribe`; the pump thread is
started by the app's server registry.

**Risks.** (1) `session/prompt` blocks: the writer must not hold the session lane for the whole
turn — dispatch the prompt and let `PromptFinished` end it (this is what `WriteLane` exists
for, `wire.rs:242-251`). (2) Id synthesis: agents send `messageId: null`; the ordinal counter
must be per `(session, kind)` or parts interleave (`transcript.rs:718-724`). (3) `plan` →
`todowrite` is a fake tool part in the transcript — it must be `ToolStatus::Completed` and named
exactly `todowrite`, and the timeline already hides those calls (`todos.rs:3-5`). (4) ACP
`ToolCall.title` is required but `name` is not: use `title` for `Part.title` and a
`kind`-derived `name` so `tool_title`'s icons still resolve (`parse.rs:44-58`).

**Verify headlessly.** `--snap` a fixture-shaped transcript *and* a live run against
`opencode acp` in a scratch subject dir, snapshotting after the first step: the
`agent_message_chunk` → `Part::Text` path is visible in the PNG (text rows) and in the debug
bar's token count.

### WP-C — session persistence and the store-backed index

**Owns:** `crates/larry-library/src/sessions.rs` (new; `crates/larry-library` is worker D's crate —
coordinate the file, not the crate), `apps/desktop/src/workspace/backend/store.rs` (new),
`apps/desktop/src/workspace/search/recent_page.rs` (read path only).

**Work.** Write `<subject>/sessions/<id>.jsonl` from the same `Incoming::Event` stream the
timeline applies (one line per event, plus a `header` line with `sessionId`, `cwd`, `agent`,
`model`, `created`). Answer `/api/session` and `/api/session/{id}/message` from it. Implement
`session/load` where advertised and the preamble-replay fallback where not.

**Entry points.** `Backend::read` for the two session paths; `Write::Start`/`Send` for the
header; `Write::Delete`/`Archive`/`Rename` for the mutations.

**Risks.** (1) Event stream ≠ page shape: pages are `{ data: [Message] }` with `content[]`
parts, while the jsonl holds events. Either store events and re-fold them on read (cheap,
exact) or store folded messages (smaller, lossier). Recommend **store events, fold on read**,
because `Transcript::apply_from` is already the fold. (2) `parse_messages` sorts by
`time.created` then id (`parse.rs:188`) — a folded page must carry both. (3) Reopening must
not double-apply: the app merges pages into a live transcript (`merge_from`), so a store page
that lags the stream must keep streamed text (`transcript.rs:141-175`).

**Verify headlessly.** Kill the app mid-turn on a live session, relaunch `--live`, `--snap`:
the partial reply must be on screen from the store. Then send a follow-up prompt and confirm the
agent has context (visible as a coherent answer in the next PNG).

### WP-D — pickers, modes and commands

**Owns:** `crates/session-view/src/pickers/{mod.rs,cache.rs,host.rs}`,
`crates/session-view/src/dock/permission.rs` (button set only),
`features/connect/src/{catalog.rs,picker_reads.rs}`,
`features/composer-input/src/slash.rs`, `apps/desktop/src/session/composer/{pickers/mod.rs,slash.rs}`,
`apps/desktop/src/dialogs/model_picker/mod.rs`.

**Work.** Teach the pickers to read one shape for both worlds: mode list from
`SessionModeState.availableModes` → agent rows (ACP `SessionMode { id, name, description }` maps
one-to-one onto the agent row's name/description; the row's `model` comes from the mode's
`_meta`); model/effort from `SessionConfigOption` (`select` → a `SessionConfigSelectOption`
list, `boolean` → a toggle). `larry-pedagogy`'s six modes (Learn/Drill/Practice/Placement/
Design/Ask) are seeded as the mode list when the agent offers none, so the picker is never
empty. Commands come from `available_commands_update`. Then the one UI change in the plan: the
permission dock renders only the options the agent actually offered.

**Entry points.** `PickerHost::picker_running` / `picker_model_opening`
(`session/composer/pickers/mod.rs:39, 63`), `SlashHost::slash_live_server`
(`session/composer/slash.rs:48`), `dock/permission.rs:345`.

**Risks.** (1) `pick_reads` currently *clones a `Server`* into the feature and GETs
`/api/provider` itself (`features/connect/src/catalog.rs:234`); that must keep working — it
will, because `Server::get` survives, but the ACP backend's `/api/provider` must be cheap and
cached. (2) `Model.key = "provider:id"` and `ModelRef { id, provider, variant }` are load-bearing
for the selection round-trip (`model/mod.rs:129-152`); ACP config values are opaque strings, so
encode `provider:id:variant` in `value_id` and split on read. (3) The dock-button change must
keep the existing three-way `"once"/"always"/"reject"` mapping for the opencode-HTTP world
until WP-E removes it.

**Verify headlessly.** `--snap` the model flyout and the agent popover in a story
(`--playground 'Composer/Pickers'`), plus the permission dock story
(`session/timeline/permission/stories.rs:19` drives `decide(s, id, "once", tx)`); a three-button
dock for an agent that offered two options is the regression to look for.

### WP-E — prune the opencode-only surfaces, rebrand the vocabulary

> **Superseded by `docs/larry/PRUNE.md` (WP-E1 audit).** Do not `#[cfg]` the `with_feature` lines: `StateSlots::get`
> panics on an unregistered slot. Wrap the *contributions* in `if !cfg!(feature = "larry")` and keep every `register_slot`.

**Owns:** `apps/desktop/src/kernel.rs` (feature list), `apps/desktop/src/surfaces/{terminal,review,office,updater}.rs`,
`apps/desktop/src/dialogs/{connect,mcp}`, `features/{terminal-surface,review,office,mcp}/`,
`plugins/{terminal,review,browser,microsoft-office,file}/plugin.toml`,
`crates/opencode-i18n/locales/rune/en.json`, `assets/`.

**Work.** The appendix (§5) is the checklist. Mechanically: wrap the `b.with_feature(...)` lines
in `kernel.rs:98-141` in `#[cfg(feature = "larry")]` (inverted: a `larry` feature that *excludes*
them, following the `office` precedent at `kernel.rs:100-101`), and rename/remove
`plugins/<id>/plugin.toml` so `build.rs:121-175` stops embedding the plugin. Then rewrite the i18n
strings. Nothing in `session-view` or the timeline changes.

**Entry points.** `kernel::build()` (`kernel.rs:91`), `plugin_host::ui::panels::providers`
(`apps/desktop/src/plugin_host/ui/panels.rs:79`), `apps/desktop/build.rs:121`.

**Risks.** (1) `#[cfg]` in a `Feature` list will break `scripts/tables-check.sh` (command/setting
tables are compared across files); the flags must gate *registration*, not the tables. (2) A
plugin whose `plugin.toml` is gone but whose id is in a saved tab (`tabs` persistence) leaves a
dangling tab: add the id to the unknown-plugin path in `panels` rather than deleting the data.
(3) `features/connect` is entangled with the model picker (WP-D); prune only the provider-auth
dialogs, not the catalog.

**Verify headlessly.** `--fixture --snap` of a session: no terminal chip, no Review tab in the
`+` menu, no browser row; then `--snap` Home and Settings (the MCP page must be gone from the
nav, not merely empty). `scripts/guardrails.sh` must exit 0.

---

## 5. Appendix — opencode-only surfaces and how to hide each

Ordered by "least code". Two mechanisms cover everything; picking the wrong one is what makes
this expensive.

1. **Remove `plugins/<id>/plugin.toml`** (or move the directory out of `plugins/`). Built-in
   plugins are embedded by `apps/desktop/build.rs:121-175` from every `plugins/<id>/` containing
   a `plugin.toml`; a panel exists only if a running plugin adds it
   (`plugin_host/ui/panels.rs:79`). This hides UI with **zero Rust**.
2. **`#[cfg(feature = "larry")]` around a `b.with_feature(...)` line** in `kernel.rs:98-141` for
   the Rust engine behind it. The precedent is already there: `#[cfg(feature = "office")]`
   (`kernel.rs:100-101`, `apps/desktop/Cargo.toml:20-23`).

| Surface | Where it lives | Hide |
| --- | --- | --- |
| **Terminal** | plugin `plugins/terminal/` (panel + `+` row); Rust `surfaces/terminal/` + `features/terminal-surface` (`TerminalSurfaceFeature`, `kernel.rs:135`); endpoints `/api/pty`, `/api/experimental/persistent-pty` | drop the plugin dir; `#[cfg]` the feature. 2 changes. |
| **Review / diff / revert** | plugin `plugins/review/`; Rust `surfaces/review/` + `features/review` (`ReviewFeature`, `kernel.rs:129`); `/api/vcs/*`, `/api/session/{id}/diff`, `…/revert/*` | drop the plugin; `#[cfg]` the feature; reads answer `Unsupported`. The rewind UI is `session/timeline/rewind.rs` — gate its `+`/menu entries on `SessionInfo.revert.is_some()`, which is always `None`. |
| **Worktrees** | `workspace/lifecycle/new_worktree/` (`WorkspaceToolsFeature`, `kernel.rs:138`), `/api/worktree`, branch picker in `session/inbox/branches.rs` | `#[cfg]` the feature; the branch picker already no-ops when the read fails (`branches.rs:212`). |
| **Office** | `crates/office-preview`, `apps/office-engine`, plugin `plugins/microsoft-office/`, `features/office` | already optional: drop `office` from `default = ["knobs", "office", "stories"]` (`apps/desktop/Cargo.toml:20`) and drop the plugin. Zero new code. |
| **Browser engine** | `crates/browser-pane`, `apps/browser-engine`, plugin `plugins/browser/`, `surfaces/browser/` (`BrowserFeature`, `BrowserRpcFeature`, `kernel.rs:104-107`); `/api/experimental/browser/tunnel` | drop the `browser` feature (`apps/desktop/Cargo.toml:27`) and the plugin; the `person_came`/`hold_start_gate` calls in `send.rs:177-180` are already `#[cfg(not(wasm32))]` and go with the feature. |
| **Share links** | *not present in this shell.* No share-link UI, command or endpoint exists (`grep -ri share apps/ crates/ features/` finds only unrelated uses). The nearest is the OpenCode Console/workspace link in `crates/opencode-kit/src/model/console_extensions.rs:15` (`https://opencode.ai/console`) reaching out from the settings provider pages. | drop the Console page's link, or the whole provider page with `features/connect` (WP-D/E). Nothing else to hide. |
| **MCP management UI** | `features/mcp` (`McpFeature`, `kernel.rs:119`), `dialogs/mcp.rs`, `plugins/details/` (the header popover listing "the server's MCP servers with their switches"), `/api/mcp` | drop the plugin, `#[cfg]` the feature, keep `larry`'s own MCP server invisible (it is passed in `session/new`, not user-editable). |
| **Connect / provider-auth dialog** | `features/connect` (`ConnectFeature`, `kernel.rs:110`), `dialogs/connect.rs`, `/api/integration*`, `/api/credential/*`, `AuthMethod` | keep the catalog fetch (WP-D needs `/api/provider`), hide the dialog entry points and replace with a per-provider `authenticate` action (§3.5). |
| **Pairing / remote servers** | `workspace/servers/pairing.rs`, `/api/pair`, `servers.json`, the multi-server dialog | `#[cfg]` the dialog; the registry can keep listing one server. |
| **Jobs / automations** | `surfaces/automations` (`AutomationsFeature`), `/api/experimental/{job,automation}` | `#[cfg]` the feature; job events (`model/job.rs`) simply never arrive. |
| **Updater / telemetry** | `surfaces/updater.rs` (already `#[cfg(not(wasm32))]`, `kernel.rs:102-103`), `opencode_platform::telemetry` | worker F's job; add to the same `larry` gate. |
| **Debug / perf / egg plugins** | `plugins/{debug,perf,egg}/` | drop the dirs in release packaging; no code. |

Note on the JS-plugin lever: `build.rs` keys on the presence of `plugin.toml`, so a
`plugins/terminal/` left on disk without its manifest is simply not embedded. That is the
cheapest possible "hide", and it is revertible with `git checkout`.

---

## 6. Decisions I made, open questions, and what I did not verify

**Decisions.**

1. **The seam is `Server`, not a new trait over the UI.** The channel protocol
   (`Request`/`Write`/`Incoming`) is real but incomplete — 37 direct `Server::get`-family call sites and
   `boot::First::fetch`'s seven startup reads bypass it. A `Backend` trait *inside* `Server`
   covers both with one abstraction; a channel-only seam would have left the boot path and every
   `features/*` reader unreachable from ACP.
2. **Translate into opencode's event vocabulary** rather than growing a second reducer. The
   fixture backend proves this works (`Source::Fixture`, `app.rs:35`, `tick.rs:97-129`).
3. **The ACP impl lives in `apps/desktop/src/workspace/backend/`**, not in `larry-acp` and not in
   a fifth crate, because the root `Cargo.toml` must not change (PLAN §5) and `larry-acp` must
   stay free of opencode types.
4. **Store events, fold on read** for `sessions/*.jsonl` (WP-C) — `apply_from` is already the fold.
5. **`plan` → a synthetic `todowrite` part**, so the todo pill, its cache key and its revert
   boundary logic are untouched (`features/timeline-extras/src/todos.rs:3-5, 77-116`).
6. **`Backend::Acp` is native-only**; `apps/web` keeps one variant.
7. **`WireKind::Unsupported`** is a new variant for paths the ACP backend does not answer, so a
   hidden surface reads as unsupported rather than as a network failure.
8. **One UI change is accepted** — the permission dock's button set (WP-D) — because the
   alternative (fabricating options the agent did not offer) silently grants or denies the wrong
   thing.

**Open questions for the orchestrator.**

- `larry-library` is worker D's crate; WP-C adds `sessions.rs` to it. Either D owns the file
  (and WP-C shrinks to the app-side store) or the ownership is split by file. I recommend the
  former.
- `apps/desktop/Cargo.toml` is worker F's. WP-B needs one line; F should add it up front.
- Does `opencode acp` advertise `sessionCapabilities.list` / `loadSession`? If not, §3.5's
  store-first path is the *only* path and `session/load` is dead code from day one. Worth a
  probe before WP-C sizes its fallback.

**Not verified.** No `cargo build`/`check` was run (PLAN §5: another worker owns the build). I
did not execute an ACP agent, so the event mapping in §3.4 is derived from the v1 schema and
from `larry-acp`'s typed `AcpEvent` (`crates/larry-acp/src/events.rs:19-60`), not from observed
traffic — in particular the *ordering* guarantees (does an agent send `tool_call` before the
`agent_message_chunk` that announces it?) are the first thing WP-B should print while watching a
live `opencode acp` run. `crates/larry-acp` landed while this was written: `AcpClient` now has `spawn`, `initialize`,
`new_session`, `load_session`, `prompt`, `cancel`, `set_mode`, `set_config_option`,
`respond_permission`, `shutdown` (`crates/larry-acp/src/client.rs:97-342`) and
`providers::detect -> ProviderSpec` (`providers.rs:193`). WP-B should read those signatures rather
than the doc example, and confirm `PromptHandle`/`AcpEvent::PromptFinished` cover the turn
accounting §3.4 assumes.

---

## 7. Observed ACP facts (worker B, live runs, 2026-12-06)

These come from live runs; where they contradict §3.4's assumptions, they win. Raw logs: `target/acp-sandbox/v-*.log`.

* **Capabilities.** opencode 1.19.6 has `loadSession` plus `sessionCapabilities {list, resume, close}` and MCP over http and sse.
  Mistral Vibe 3.1.5 has `loadSession` plus `{list, close}`, but its MCP is **stdio only**, so Larry must offer `larry` as a
  stdio MCP server there (the `larry-mcp` stdio bridge). Gemini 0.72.0 has `loadSession` and MCP over http and sse.
* **Modes.** opencode offers **no `modes`**. Its mode is a `configOptions` entry `mode` (build/plan), and the model is
  `configOptions.model` (116 choices). Vibe offers both `modes` and the `configOptions` `mode`, `model` and `thinking`. So
  pickers read `configOptions` first and fall back to `modes`. Larry's pedagogical modes (Learn/Review/…) are Larry's,
  sent as the preamble, and never mapped onto provider modes.
* **Turn order (opencode).** `available_commands_update` → many `agent_thought_chunk` → `tool_call` (generic
  title such as `bash`, status Pending) → first `tool_call_update` carries the real title and command → updates for
  **several calls in flight, interleaved by `tool_call_id`** → Completed with `content` and `raw_output` → more thoughts →
  `agent_message_chunk` (assistant text only *after* the tools) → `usage_update {used, size, cost}` → `PromptFinished`.
  No `plan` and no `request_permission` (bash is auto-approved in build mode).
* **Vibe** echoes the prompt as `user_message_chunk`, sends `session_info_update {title}` and cumulative
  `usage_update` (cost in `_meta`). The translator must de-duplicate the echoed user message against the one it already shows.
* **Cancel:** `usage_update{used:0}` → `PromptFinished(Cancelled)`, with no partial text.
* **session/load** replays the earlier `user_message_chunk` and `agent_message_chunk` before the new turn. On reopen, prefer
  the store (WP-C) for display and use `load_session` only to restore agent context; drop the replay events.
* Claude Code (`@zed-industries/claude-code-acp`) and Codex (`codex-acp`) adapters are not installed here, so they are untested.

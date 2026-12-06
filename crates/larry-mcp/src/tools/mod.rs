//! The `learn_*` tool table: name, model-facing description, JSON Schema (through schemars, as rmcp
//! expects) and handler for each tool. The pedagogy lives in these descriptions and in the handlers
//! that refuse what the doctrine forbids, so it holds under any ACP agent or model.

pub mod annotate;
pub mod ask;
pub mod code;
pub mod context;
pub mod explain;
pub mod grade;
pub mod graph;
pub mod lesson;
pub mod objective;
pub mod phase;
pub mod plan;
pub mod problem;
pub mod progress;
pub mod review;
pub mod skillmap;
pub mod source;
pub mod state;
pub mod viz;

use std::sync::Arc;

use larry_library::{Curriculum, Library, Objective, SkillMap, Subject};
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::session::SessionKey;
use crate::state::Server;

/// Everything a handler may touch: the shared server, and the session that called.
#[derive(Clone)]
pub struct Ctx {
    server: Arc<Server>,
    session: SessionKey,
}

impl Ctx {
    pub fn new(server: Arc<Server>, session: SessionKey) -> Self {
        Self { server, session }
    }

    pub fn library(&self) -> Result<Library> {
        self.server.library()
    }

    pub fn subject(&self) -> Result<Subject> {
        Subject::open(self.session.subject_dir()).map_err(|e| Error::tool("subject", e))
    }

    pub fn session_id(&self) -> &str {
        self.session.session_id()
    }

    /// The session id when non-empty/non-whitespace, so evidence never records `Some("")`.
    pub fn non_empty_session_id(&self) -> Option<&str> {
        let id = self.session.session_id().trim();
        (!id.is_empty()).then_some(id)
    }

    /// The objective slug pinned on this session, if any.
    pub fn session_objective(&self) -> Option<&str> {
        self.session.objective()
    }

    /// The objective a tool works in: the call's `objective`, else the session's, else the subject's
    /// active objective. All three missing is an actionable error, not a guess.
    pub fn objective(&self, requested: Option<&str>) -> Result<Objective> {
        let subject = self.subject()?;
        let slug = match requested {
            Some(slug) => slug.to_owned(),
            None => match self.session.objective() {
                Some(slug) => slug.to_owned(),
                None => subject
                    .meta()
                    .active_objective
                    .clone()
                    .ok_or_else(|| {
                        Error::new(format!(
                            "no objective is active for subject `{}`: create one with learn_objective_create, or pass `objective`",
                            subject.slug()
                        ))
                    })?,
            },
        };
        subject.objective(&slug).map_err(|e| Error::tool(&format!("objective `{slug}`"), e))
    }

    pub fn curriculum(&self) -> Result<Curriculum> {
        self.subject()?.curriculum().map_err(|e| Error::tool("curriculum", e))
    }

    pub fn ask_with(
        &self,
        question: &larry_library::ask::Question,
        timeout: Option<std::time::Duration>,
    ) -> Result<crate::ask::Settled> {
        self.server.ask(&self.session, question, timeout)
    }

    pub fn ask_timeout(&self) -> std::time::Duration {
        self.server.ask_timeout
    }

    /// Remembers the question a later `learn_grade` refers to, with the objective it was asked in.
    pub fn remember(&self, objective: &str, question: &larry_library::ask::Question) {
        self.server.remember(objective, question);
    }

    /// Forgets an unanswered question (cancelled or timed out) so it cannot be graded later.
    pub fn forget(&self, question_id: &str) {
        self.server.forget(question_id);
    }

    /// Records the automatic grade computed for a choice question once answered.
    pub fn record_auto_result(&self, question_id: &str, auto_result: Option<larry_library::EvidenceResult>) {
        self.server.record_auto_result(question_id, auto_result);
    }

    /// The objective, question, and choice `auto_result` a `learn_grade` names, when this process
    /// remembers it.
    pub fn recalled(&self, question_id: &str) -> Option<crate::state::AskedRecord> {
        self.server.question(question_id)
    }

    pub fn today(&self) -> String {
        larry_library::date::today()
    }
}

/// The subject a tool call works on: the `subject` argument when the model named one, else the
/// session's own.
pub fn subject_of(ctx: &Ctx, requested: Option<&str>) -> Result<Subject> {
    match requested.map(str::trim).filter(|slug| !slug.is_empty()) {
        Some(slug) => {
            let library = ctx.library()?;
            library.subject(slug).map_err(|e| Error::tool(&format!("subject `{slug}`"), e))
        }
        None => ctx.subject(),
    }
}

/// The arguments of a tool call, as MCP carries them.
pub type ArgumentsMap = serde_json::Map<String, Value>;

/// A tool's input: a typed struct whose schemars schema is the tool's `inputSchema`, and whose serde
/// deserialization is the tool's argument validation.
pub trait Arguments: DeserializeOwned + JsonSchema {
    /// The tool the arguments belong to, for error messages.
    const TOOL: &'static str;

    fn parse(arguments: &ArgumentsMap) -> Result<Self> {
        serde_json::from_value(Value::Object(arguments.clone())).map_err(|error| {
            Error::new(format!(
                "{}: {error}. Call tools/list to see this tool's arguments",
                Self::TOOL
            ))
        })
    }
}

/// A tool handler in the table: the arguments come in as the tool's schema, the reply goes out.
pub type Run = fn(&Ctx, &ArgumentsMap) -> Result<Reply>;

/// One tool: its contract and its handler.
pub struct Tool {
    pub name: &'static str,
    /// Human-readable title for a tool picker.
    pub title: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    pub run: Run,
    /// No writes: the app may render these without a permission prompt.
    pub read_only: bool,
}

/// What a handler returns: the model reads `text`, the app renders `structured`.
pub struct Reply {
    pub text: String,
    pub structured: Value,
}

impl Reply {
    /// The JSON result as both the structured content and the text.
    pub fn json(value: Value) -> Self {
        let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned());
        Self { text, structured: value }
    }

    /// Its own text (the ASCII skill map) with the same facts structured.
    pub fn text(text: impl Into<String>, structured: Value) -> Self {
        Self { text: text.into(), structured }
    }

    /// The MCP result: the text as content, the value as `structuredContent`.
    pub fn into_result(self) -> CallToolResult {
        let mut result = CallToolResult::structured(self.structured);
        result.content = vec![ContentBlock::text(self.text)];
        result
    }
}

pub const TOOLS: &[Tool] = &[
    context::TOOL,
    objective::TOOL,
    skillmap::INIT,
    skillmap::PLACE,
    skillmap::UPDATE,
    skillmap::EVIDENCE,
    plan::SET,
    plan::ADVANCE,
    lesson::TOOL,
    review::TOOL,
    problem::ASK,
    problem::CONCLUDE,
    graph::TOOL,
    progress::TOOL,
    ask::TOOL,
    grade::TOOL,
    explain::TOOL,
    phase::TOOL,
    state::EXPORT,
    state::IMPORT,
    code::TOOL,
    code::HELP,
    viz::TOOL,
    source::SEARCH,
    source::INGEST,
    source::MATERIALS_LIST,
    source::MATERIALS_PEEK,
    annotate::LIST,
    annotate::POINT,
];

/// The schema a tool's `inputSchema` carries, straight from its arguments struct.
pub fn schema_of<A: JsonSchema>() -> Value {
    serde_json::to_value(rmcp::schemars::schema_for!(A)).unwrap_or_else(|_| json!({ "type": "object" }))
}

/// `tools/list`'s tools, in table order.
pub fn tools() -> Vec<rmcp::model::Tool> {
    TOOLS.iter().map(crate::server::tool_of).collect()
}

/// One tool's definition, for rmcp's `get_tool`.
pub fn get(name: &str) -> Option<rmcp::model::Tool> {
    TOOLS.iter().find(|tool| tool.name == name).map(crate::server::tool_of)
}

/// Runs `name` with `arguments`. An unknown tool is an error the model can correct from `tools/list`;
/// a tool that fails is a tool result with `isError: true`, so the message reaches the model.
pub fn call(ctx: &Ctx, name: &str, arguments: &ArgumentsMap) -> Result<Reply> {
    let tool = TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .ok_or_else(|| Error::new(format!("unknown tool `{name}`; call tools/list to see the learn_* tools")))?;
    (tool.run)(ctx, arguments)
}

/// The JSON view of a skill map: levels, evidence counts and the review dates.
pub fn skill_map_json(map: &SkillMap, today: &str) -> Value {
    let subskills: Vec<Value> = map
        .subskills
        .iter()
        .map(|subskill| {
            let passes = larry_library::evidence::since_last_change(subskill)
                .into_iter()
                .filter(|entry| entry.is_countable_pass())
                .count();
            json!({
                "id": subskill.id,
                "name": subskill.name,
                "parent": subskill.parent,
                "level": subskill.level,
                "passes_since_last_change": passes,
                "last_reviewed": subskill.last_reviewed,
                "next_review": subskill.next_review,
                "due": subskill.next_review.as_deref().is_some_and(|next| next <= today),
                "misconceptions": subskill
                    .misconceptions
                    .iter()
                    .filter(|misconception| misconception.is_open())
                    .map(|misconception| misconception.text.clone())
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "topic": map.topic,
        "target_level": map.target_level,
        "percent": map.overall_percent(),
        "mastered": map.is_mastered(),
        "ask_seq": map.ask_seq,
        "subskills": subskills,
    })
}

/// The JSON view of an objective's metadata.
pub fn objective_json(objective: &Objective) -> Value {
    json!({
        "slug": objective.slug(),
        "title": objective.title(),
        "goal": objective.goal(),
        "target_level": objective.target_level(),
        "status": objective.status().as_str(),
        "phase": objective.phase().as_str(),
        "phase_badge": objective.phase().badge(),
        "diagnostic_skipped": objective.diagnostic_skipped(),
        "dir": objective.dir().display().to_string(),
    })
}

/// A text file's content, capped so a tool result stays readable: a curriculum is a summary, not a
/// paste.
pub fn cap(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}\n[… {} more characters; read the file for the rest]", text.chars().count() - max)
}

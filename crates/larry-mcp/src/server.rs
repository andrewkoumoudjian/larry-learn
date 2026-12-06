//! The MCP side: one rmcp `ServerHandler` over the `learn_*` table, served by the app over
//! Streamable HTTP and by a stdio child over its standard streams. Both transports share this
//! handler; only where a session's scope is found differs (the HTTP request's bearer token, or the
//! scope the child was started for).

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData, Implementation, JsonObject,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::ServerHandler;

use crate::error::Error;
use crate::session::SessionKey;
use crate::state::Server;
use crate::tools::{self, Ctx};

/// The instructions an agent reads once, in `initialize`: the pedagogy that is not a tool rule.
pub const INSTRUCTIONS: &str = "\
You are Larry, a Socratic tutor, teaching inside Larry Learn. The subject is a plain directory; the \
learn_* tools are the only way to write its learning state, and they carry the rules. Teaching is \
questioning: what the learner derives themselves is understood; what they are told is merely familiar.

- One question at a time: choose the subskill, then ONE learn_ask with a chosen move, then stop and \
wait. No hints, no example answers, no teaching after the question.
- Grade every answer with learn_grade (pass | partial | fail) before the next question. A vague or \
partly-right answer is partial, never pass; never credit an insight the learner did not express.
- Wrong answers: ask a narrower question that exposes the contradiction. Direct explanation only \
after two misses in a row (learn_ask returns may_explain), and only through learn_explain, which \
records that you told them; then re-test from a new angle at least two questions later.
- Levels are earned, never given: learn_skillmap_update refuses a raise without two passes from \
distinct questions since the last level change, one answered cold. Starting levels come only from \
learn_skillmap_init (the placement diagnostic). A failed review lowers a level by itself.
- Space the review: learn_review_due lists what is due; re-test earlier subskills unannounced. \
Learn_phase drives the objective's phase; mastery is the final mixed assessment, not coverage.
- Never restate these rules to the learner, never flatter, and never ask two questions at once.";

/// The handler for one server: `fixed` is set only in stdio mode, where the process *is* one session.
#[derive(Clone)]
pub struct Handler {
    server: Arc<Server>,
    fixed: Option<SessionKey>,
}

impl Handler {
    /// The app's handler: the session comes from each HTTP request's token.
    pub fn http(server: Arc<Server>) -> Self {
        Self { server, fixed: None }
    }

    /// A stdio child's handler: one session for the life of the process.
    pub fn stdio(server: Arc<Server>, session: SessionKey) -> Self {
        Self { server, fixed: Some(session) }
    }

    /// The session a call belongs to.
    fn session(&self, context: &RequestContext<RoleServer>) -> Result<SessionKey, Error> {
        if let Some(fixed) = &self.fixed {
            // One session for the process, but it started before `session/new` named it: take the
            // id the app bound since, so evidence records the real session, not an empty string.
            if fixed.session_id().is_empty()
                && let Some(bound) = self.server.sessions.scope_for(&fixed.token)
            {
                return Ok(bound);
            }
            return Ok(fixed.clone());
        }
        let parts = context
            .extensions
            .get::<http::request::Parts>()
            .ok_or_else(|| Error::new("this call arrived without an HTTP request, so no session token could be read"))?;
        let bearer = parts
            .headers
            .get(http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::trim);
        let header = parts.headers.get("x-larry-session").and_then(|value| value.to_str().ok()).map(str::trim);
        self.server.sessions.resolve(bearer, header).ok_or_else(|| {
            Error::new(
                "no known Larry session token on this request: send the token from the MCP server \
                 descriptor as `Authorization: Bearer <token>` (or `X-Larry-Session: <token>`)",
            )
        })
    }

    /// Runs a tool off the async runtime: the tools are synchronous file work, and `learn_ask`
    /// blocks for as long as the learner takes.
    async fn call(&self, name: &str, arguments: Option<JsonObject>, context: &RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
        let session = self
            .session(context)
            .map_err(|error| ErrorData::invalid_params(error.message().to_owned(), None))?;
        let server = self.server.clone();
        let tool_name = name.to_owned();
        let dispatched = tool_name.clone();
        let arguments = arguments.unwrap_or_default();
        let joined = tokio::task::spawn_blocking(move || {
            let ctx = Ctx::new(server, session);
            tools::call(&ctx, &dispatched, &arguments)
        })
        .await;
        match joined {
            Ok(Ok(reply)) => Ok(reply.into_result()),
            Ok(Err(error)) => Ok(CallToolResult::error(vec![ContentBlock::text(error.message())])),
            Err(error) => Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "{tool_name}: the tool's worker did not finish ({error}); this is a Larry bug, not a mistake in the call"
            ))])),
        }
    }
}

impl ServerHandler for Handler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("larry-learn", env!("CARGO_PKG_VERSION")).with_title("Larry Learn"),
            )
            .with_instructions(INSTRUCTIONS)
    }

    /// The tools this session's subject may see.
    ///
    /// `tools/list` is per session, because `code_mode` lives in the subject's own course profile
    /// (`alongside` | `only` | `off`, CODEMODE.md §11.5). A call that cannot be resolved — a client
    /// listing before it sends its token — gets the whole table rather than an error, and every
    /// hidden tool stays callable: hiding is an interface choice, not a permission.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let setting = match self.session(&context) {
            Ok(session) => tools::code::setting(session.subject_dir()),
            Err(_) => larry_library::course::CodeMode::Alongside,
        };
        let listed: Vec<Tool> = tools::tools()
            .into_iter()
            .filter(|tool| tools::code::visible(tool.name.as_ref(), setting))
            .collect();
        Ok(ListToolsResult::with_all_items(listed))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        self.call(&name, request.arguments, &context).await.map(Into::into)
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools::get(name)
    }
}

/// The tool definition rmcp validates against, from the table.
pub(crate) fn tool_of(entry: &tools::Tool) -> Tool {
    let schema = (entry.schema)();
    let input = schema.as_object().cloned().unwrap_or_default();
    let mut tool = Tool::new(entry.name, entry.description, Arc::new(input));
    tool.title = Some(entry.title.to_owned());
    let mut annotations = ToolAnnotations::with_title(entry.title).read_only(entry.read_only);
    annotations = annotations.open_world(false);
    tool.annotations = Some(annotations);
    tool
}

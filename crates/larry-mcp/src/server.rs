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

/// Cancels any pending `learn_ask` question for `token` if the calling future is dropped before
/// completing (client disconnect or MCP `notifications/cancelled`).
pub(crate) struct CancelAskGuard {
    server: Arc<Server>,
    token: String,
    armed: bool,
}

impl CancelAskGuard {
    pub(crate) fn new(server: Arc<Server>, token: String) -> Self {
        Self { server, token, armed: true }
    }

    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelAskGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.server.questions.cancel_session(&self.token);
        }
    }
}

/// How the handler executes tools: directly against an in-process [`Server`], or proxied over
/// loopback HTTP to the parent app's [`Server`] when running as `--larry-mcp-stdio`.
#[derive(Clone)]
enum Target {
    Local {
        server: Arc<Server>,
        fixed: Option<SessionKey>,
    },
    Proxy {
        base_url: String,
        token: String,
    },
}

/// The handler for one server.
#[derive(Clone)]
pub struct Handler {
    target: Target,
}

impl Handler {
    /// The app's handler: the session comes from each HTTP request's token.
    pub fn http(server: Arc<Server>) -> Self {
        Self { target: Target::Local { server, fixed: None } }
    }

    /// A standalone stdio child's handler: one session for the life of the process.
    pub fn stdio(server: Arc<Server>, session: SessionKey) -> Self {
        Self { target: Target::Local { server, fixed: Some(session) } }
    }

    /// A proxied stdio child's handler: forwards every `tools/list` and `tools/call` to the parent
    /// app's loopback HTTP `LarryMcp` server so there is only one authoritative `Server`.
    pub fn stdio_proxy(base_url: String, token: String) -> Self {
        Self { target: Target::Proxy { base_url, token } }
    }

    /// The session a local call belongs to.
    fn session(server: &Server, fixed: Option<&SessionKey>, context: &RequestContext<RoleServer>) -> Result<SessionKey, Error> {
        if let Some(fixed) = fixed {
            if fixed.session_id().is_empty()
                && let Some(bound) = server.sessions.scope_for(&fixed.token)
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
        server.sessions.resolve(bearer, header).ok_or_else(|| {
            Error::new(
                "no known Larry session token on this request: send the token from the MCP server \
                 descriptor as `Authorization: Bearer <token>` (or `X-Larry-Session: <token>`)",
            )
        })
    }

    /// Runs a tool off the async runtime: the tools are synchronous file work, and `learn_ask`
    /// blocks for as long as the learner takes.
    async fn call(&self, name: &str, arguments: Option<JsonObject>, context: &RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
        match &self.target {
            Target::Local { server, fixed } => {
                let session = Self::session(server, fixed.as_ref(), context)
                    .map_err(|error| ErrorData::invalid_params(error.message().to_owned(), None))?;
                let server_clone = server.clone();
                let mut guard = (name == "learn_ask")
                    .then(|| CancelAskGuard::new(server.clone(), session.token.clone()));
                let tool_name = name.to_owned();
                let dispatched = tool_name.clone();
                let arguments = arguments.unwrap_or_default();
                let joined = tokio::task::spawn_blocking(move || {
                    let ctx = Ctx::new(server_clone, session);
                    tools::call(&ctx, &dispatched, &arguments)
                })
                .await;
                if let Some(guard) = guard.as_mut() {
                    guard.disarm();
                }
                match joined {
                    Ok(Ok(reply)) => Ok(reply.into_result()),
                    Ok(Err(error)) => Ok(CallToolResult::error(vec![ContentBlock::text(error.message())])),
                    Err(error) => Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                        "{tool_name}: the tool's worker did not finish ({error}); this is a Larry bug, not a mistake in the call"
                    ))])),
                }
            }
            Target::Proxy { base_url, token } => {
                let base_url = base_url.clone();
                let token = token.clone();
                let name = name.to_owned();
                let arguments = arguments.unwrap_or_default();
                let joined = tokio::task::spawn_blocking(move || proxy_call(&base_url, &token, &name, &arguments)).await;
                match joined {
                    Ok(Ok(result)) => Ok(result),
                    Ok(Err(error)) => Ok(CallToolResult::error(vec![ContentBlock::text(error.message())])),
                    Err(error) => Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                        "larry-mcp proxy worker did not finish: {error}"
                    ))])),
                }
            }
        }
    }
}

fn proxy_list_tools(base_url: &str, token: &str) -> Result<Vec<Tool>, Error> {
    let url = format!("{}/v1/tools", base_url.trim_end_matches('/'));
    let agent: ureq::Agent = net_trust::agent_config()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .header("authorization", format!("Bearer {token}"))
        .call()
        .map_err(|e| Error::new(format!("larry-mcp proxy: GET {url} failed: {e}")))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| Error::new(format!("larry-mcp proxy: failed reading {url}: {e}")))?;
    serde_json::from_str(&text)
        .map_err(|e| Error::new(format!("larry-mcp proxy: invalid tool list from {url}: {e}")))
}

fn proxy_call(base_url: &str, token: &str, name: &str, arguments: &JsonObject) -> Result<CallToolResult, Error> {
    let url = format!("{}/v1/call", base_url.trim_end_matches('/'));
    let body = serde_json::to_string(&serde_json::json!({ "name": name, "arguments": arguments }))
        .map_err(|e| Error::new(format!("larry-mcp proxy: could not encode {name}: {e}")))?;
    // Allow long waits for `learn_ask` (up to 1h + margin); other calls complete quickly.
    let timeout = if name == "learn_ask" {
        std::time::Duration::from_secs(3_660)
    } else {
        std::time::Duration::from_secs(120)
    };
    let agent: ureq::Agent = net_trust::agent_config().timeout_global(Some(timeout)).build().into();
    let mut response = agent
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .send(body.as_str())
        .map_err(|e| Error::new(format!("larry-mcp proxy: POST {url} ({name}) failed: {e}")))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| Error::new(format!("larry-mcp proxy: failed reading reply for {name}: {e}")))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| Error::new(format!("larry-mcp proxy: invalid JSON reply for {name}: {e}")))?;
    if value["ok"].as_bool() == Some(true) {
        let structured = value.get("structured").cloned().unwrap_or(serde_json::Value::Null);
        let text = value["text"].as_str().unwrap_or_default().to_owned();
        let mut result = CallToolResult::structured(structured);
        result.content = vec![ContentBlock::text(text)];
        Ok(result)
    } else {
        let err = value["error"].as_str().unwrap_or("the parent Larry app refused the tool call");
        Ok(CallToolResult::error(vec![ContentBlock::text(err.to_owned())]))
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
        match &self.target {
            Target::Local { server, fixed } => {
                let setting = match Self::session(server, fixed.as_ref(), &context) {
                    Ok(session) => tools::code::setting(session.subject_dir()),
                    Err(_) => larry_library::course::CodeMode::Alongside,
                };
                let listed: Vec<Tool> = tools::tools()
                    .into_iter()
                    .filter(|tool| tools::code::visible(tool.name.as_ref(), setting))
                    .collect();
                Ok(ListToolsResult::with_all_items(listed))
            }
            Target::Proxy { base_url, token } => {
                let base_url = base_url.clone();
                let token = token.clone();
                let listed = tokio::task::spawn_blocking(move || proxy_list_tools(&base_url, &token))
                    .await
                    .ok()
                    .and_then(|res| res.ok())
                    .unwrap_or_else(tools::tools);
                Ok(ListToolsResult::with_all_items(listed))
            }
        }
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

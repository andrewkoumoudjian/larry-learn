//! The app's transport: MCP Streamable HTTP on loopback, with an ephemeral port and a bearer check in
//! front of rmcp's service. One endpoint (`/mcp`) serves every session; the token in the request
//! picks the session (see [`crate::session`]). `/v1/ask` is the stdio child's question bridge.
//!
//! The runtime lives on a thread of its own, so the app's API to this crate stays synchronous, and
//! binding happens before the thread starts, so `start` can return the port it got.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use larry_library::ask::Question;
use crate::error::{Error, Result};
use crate::server::{CancelAskGuard, Handler};
use crate::state::Server;
use crate::tools::{self, Ctx};

/// A running loopback server: its address, the thread's cancellation token and the thread.
pub struct Running {
    addr: SocketAddr,
    cancel: CancellationToken,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    /// `http://127.0.0.1:<port>`, without a trailing slash.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Stops the server and joins its thread.
    pub fn stop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("larry-mcp: the MCP HTTP thread panicked while stopping");
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Binds `bind` (usually `127.0.0.1:0`), then serves MCP on that port from a thread of its own.
pub fn start(server: Arc<Server>, bind: SocketAddr) -> Result<Running> {
    let listener = std::net::TcpListener::bind(bind)
        .map_err(|e| Error::new(format!("could not bind the MCP endpoint at {bind}: {e}")))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| Error::new(format!("could not make the MCP endpoint non-blocking: {e}")))?;
    let addr = listener
        .local_addr()
        .map_err(|e| Error::new(format!("could not read the MCP endpoint's address: {e}")))?;
    let cancel = CancellationToken::new();
    let thread_cancel = cancel.clone();
    let thread = std::thread::Builder::new()
        .name("larry-mcp".to_owned())
        .spawn(move || serve(server, listener, thread_cancel))
        .map_err(|e| Error::new(format!("could not start the MCP HTTP thread: {e}")))?;
    Ok(Running { addr, cancel, thread: Some(thread) })
}

fn serve(server: Arc<Server>, listener: std::net::TcpListener, cancel: CancellationToken) {
    let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("larry-mcp: could not start the MCP runtime: {error}");
            return;
        }
    };
    runtime.block_on(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("larry-mcp: could not take the MCP listener: {error}");
                return;
            }
        };
        let app = router(server, cancel.clone());
        let shutdown = cancel.clone();
        if let Err(error) = axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
            .await
        {
            eprintln!("larry-mcp: the MCP HTTP server stopped: {error}");
        }
    });
}

fn router(server: Arc<Server>, cancel: CancellationToken) -> Router {
    let factory = {
        let server = server.clone();
        move || Ok(Handler::http(server.clone()))
    };
    let config = StreamableHttpServerConfig::default()
        .with_sse_keep_alive(Some(Duration::from_secs(30)))
        .with_cancellation_token(cancel);
    let mcp: StreamableHttpService<Handler, LocalSessionManager> =
        StreamableHttpService::new(factory, Arc::new(LocalSessionManager::default()), config);
    Router::new()
        .route_service("/mcp", mcp)
        .route("/v1/ask", post(ask))
        .route("/v1/tools", get(list_tools))
        .route("/v1/call", post(call_tool))
        .route("/health", get(health))
        .layer(middleware::from_fn_with_state(server.clone(), authorize))
        .with_state(server)
}

async fn health() -> &'static str {
    "ok"
}

/// Auth and DNS-rebinding defense in one place: a request must carry a registered Larry session
/// token, and a browser (which always sends `Origin`) is refused outright.
async fn authorize(State(server): State<Arc<Server>>, request: axum::extract::Request, next: Next) -> Response {
    if request.headers().contains_key(header::ORIGIN) {
        return refuse(
            StatusCode::FORBIDDEN,
            "cross-origin requests are refused: Larry's MCP endpoint is for the agent process on this machine",
        );
    }
    let bearer = token_of(request.headers(), header::AUTHORIZATION.as_str())
        .and_then(|value| value.strip_prefix("Bearer ").map(str::trim).map(str::to_owned));
    let session_header = token_of(request.headers(), "x-larry-session");
    if server.sessions.resolve(bearer.as_deref(), session_header.as_deref()).is_some() {
        return next.run(request).await;
    }
    refuse(
        StatusCode::UNAUTHORIZED,
        "a Larry session token is required: send `Authorization: Bearer <token>` with the token from the MCP server descriptor",
    )
}

fn token_of(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name).and_then(|value| value.to_str().ok()).map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned)
}

fn refuse(status: StatusCode, message: &str) -> Response {
    let mut response = (status, message.to_owned()).into_response();
    response.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/plain; charset=utf-8"));
    response
}

#[derive(Debug, Deserialize)]
struct AskRequest {
    /// The session token the child was started with.
    session: String,
    question: Question,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

/// The stdio child's bridge: pose the question in the app's dock and block until it is settled.
async fn ask(State(server): State<Arc<Server>>, Json(body): Json<AskRequest>) -> Response {
    let Some(session) = server.sessions.scope_for(&body.session) else {
        return refuse(StatusCode::UNAUTHORIZED, "unknown Larry session token");
    };
    let timeout = body
        .timeout_seconds
        .map(|seconds| Duration::from_secs(seconds.clamp(5, 3_600)))
        .unwrap_or(server.ask_timeout);
    let mut guard = CancelAskGuard::new(server.clone(), session.token.clone());
    let posed = {
        let server = server.clone();
        let question = body.question.clone();
        tokio::task::spawn_blocking(move || server.questions.pose(session, question, timeout)).await
    };
    guard.disarm();
    match posed {
        Ok(outcome) => Json(outcome).into_response(),
        Err(error) => refuse(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the question dock did not answer: {error}"),
        ),
    }
}

fn resolve_headers(server: &Server, headers: &HeaderMap) -> Option<crate::session::SessionKey> {
    let bearer = token_of(headers, header::AUTHORIZATION.as_str())
        .and_then(|value| value.strip_prefix("Bearer ").map(str::trim).map(str::to_owned));
    let session_header = token_of(headers, "x-larry-session");
    server.sessions.resolve(bearer.as_deref(), session_header.as_deref())
}

/// Proxy endpoint for `--larry-mcp-stdio`: returns the session's visible tool list from the parent
/// app's single authoritative `Server`.
async fn list_tools(State(server): State<Arc<Server>>, headers: HeaderMap) -> Response {
    let Some(session) = resolve_headers(&server, &headers) else {
        return refuse(StatusCode::UNAUTHORIZED, "unknown Larry session token");
    };
    let setting = tools::code::setting(session.subject_dir());
    let listed: Vec<rmcp::model::Tool> = tools::tools()
        .into_iter()
        .filter(|tool| tools::code::visible(tool.name.as_ref(), setting))
        .collect();
    Json(listed).into_response()
}

#[derive(Debug, Deserialize)]
struct ProxyCallRequest {
    name: String,
    #[serde(default)]
    arguments: serde_json::Map<String, Value>,
}

#[derive(Debug, Serialize)]
struct ProxyCallReply {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    structured: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Proxy endpoint for `--larry-mcp-stdio`: runs `learn_*` inside the parent app's `Server` so
/// session binding, `Sources` jobs, `Server.asked`, and `QuestionRegistry` are never split-brain.
async fn call_tool(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    Json(body): Json<ProxyCallRequest>,
) -> Response {
    let Some(session) = resolve_headers(&server, &headers) else {
        return refuse(StatusCode::UNAUTHORIZED, "unknown Larry session token");
    };
    let mut guard = (body.name == "learn_ask").then(|| CancelAskGuard::new(server.clone(), session.token.clone()));
    let tool_name = body.name.clone();
    let arguments = body.arguments;
    let server_clone = server.clone();
    let joined = tokio::task::spawn_blocking(move || {
        let ctx = Ctx::new(server_clone, session);
        tools::call(&ctx, &tool_name, &arguments)
    })
    .await;
    if let Some(guard) = guard.as_mut() {
        guard.disarm();
    }
    let reply = match joined {
        Ok(Ok(reply)) => ProxyCallReply {
            ok: true,
            text: Some(reply.text),
            structured: Some(reply.structured),
            error: None,
        },
        Ok(Err(error)) => ProxyCallReply {
            ok: false,
            text: None,
            structured: None,
            error: Some(error.message().to_owned()),
        },
        Err(error) => ProxyCallReply {
            ok: false,
            text: None,
            structured: None,
            error: Some(format!("tool worker did not finish: {error}")),
        },
    };
    Json(reply).into_response()
}

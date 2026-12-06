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
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use larry_library::ask::Question;
use crate::error::{Error, Result};
use crate::server::Handler;
use crate::state::Server;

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
}

/// The stdio child's bridge: pose the question in the app's dock and block until it is settled.
async fn ask(State(server): State<Arc<Server>>, Json(body): Json<AskRequest>) -> Response {
    let Some(session) = server.sessions.scope_for(&body.session) else {
        return refuse(StatusCode::UNAUTHORIZED, "unknown Larry session token");
    };
    let posed = {
        let server = server.clone();
        let question = body.question.clone();
        tokio::task::spawn_blocking(move || {
            let timeout = server.ask_timeout;
            server.questions.pose(session, question, timeout)
        })
        .await
    };
    match posed {
        Ok(outcome) => Json(outcome).into_response(),
        Err(error) => refuse(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the question dock did not answer: {error}"),
        ),
    }
}

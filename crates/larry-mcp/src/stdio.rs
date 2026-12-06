//! The stdio transport: what a provider that only accepts stdio MCP servers gets. The ACP stdio
//! descriptor points at the app's own executable with `--larry-mcp-stdio`; that process serves the
//! same `learn_*` tools over stdin/stdout against the subject directory, and forwards `learn_ask` to
//! the running app's question dock through the bridge the descriptor carries.

use std::sync::Arc;

use rmcp::ServiceExt;
use rmcp::transport::io::stdio_pipes;

use crate::error::{Error, Result};
use crate::server::Handler;
use crate::session::SessionKey;
use crate::state::Server;

/// Serves MCP on stdin/stdout until the agent closes the stream. Blocks the calling thread.
///
/// When `proxy_base` is `Some`, every `tools/list` and `tools/call` is forwarded to the parent
/// app's loopback HTTP `LarryMcp` server so stdio-only agents share the exact same `Server`,
/// session bindings, `Sources` ingest registry, and `QuestionRegistry` as HTTP agents.
pub fn serve(server: Arc<Server>, session: SessionKey, proxy_base: Option<String>) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| Error::new(format!("stdin/stdout MCP: could not start its runtime: {e}")))?;
    runtime.block_on(async move {
        let handler = match proxy_base {
            Some(base) => Handler::stdio_proxy(base, session.token),
            None => Handler::stdio(server, session),
        };
        let running = handler
            .serve(stdio_pipes())
            .await
            .map_err(|e| Error::new(format!("stdin/stdout MCP: could not start: {e}")))?;
        running
            .waiting()
            .await
            .map_err(|e| Error::new(format!("stdin/stdout MCP: stopped: {e}")))?;
        Ok(())
    })
}

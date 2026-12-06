//! The stdio MCP server an ACP agent launches when it only accepts stdio servers.
//!
//! The app's stdio `McpServer` descriptor points at this binary with `--larry-mcp-stdio` and the
//! environment below (see `larry_mcp::env`). The child serves the same `learn_*` tools against the
//! subject directory and forwards `learn_ask` to the running app's question dock, because only the
//! app can paint one.

use larry_mcp::{Config, LarryMcp, SessionScope, env};

fn main() {
    if let Err(error) = run() {
        eprintln!("larry-mcp stdio: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let subject_dir = var(env::SUBJECT_DIR)
        .ok_or_else(|| format!("{} is not set: the ACP stdio descriptor supplies it", env::SUBJECT_DIR))?;
    let library_root = var(env::LIBRARY_ROOT).unwrap_or_else(|| {
        std::path::Path::new(&subject_dir)
            .parent()
            .map(|parent| parent.display().to_string())
            .unwrap_or_else(|| subject_dir.clone())
    });
    let session = var(env::SESSION).unwrap_or_else(|| "ses_stdio".to_owned());
    let mut scope = SessionScope::new(&subject_dir, session);
    if let Some(objective) = var(env::OBJECTIVE) {
        scope = scope.with_objective(objective);
    }
    let mut config = Config::new(library_root, scope);
    config.token = var(env::SESSION_TOKEN);
    let bridge = var(env::BRIDGE);
    eprintln!(
        "larry-mcp stdio: serving subject {} (question bridge: {})",
        subject_dir,
        bridge.as_deref().unwrap_or("none — learn_ask will fail")
    );
    let mcp = LarryMcp::stdio(config, bridge).map_err(|error| error.to_string())?;
    mcp.serve_stdio().map_err(|error| error.to_string())
}

/// The descriptor's environment is the only channel this child gets, so reading it here is the
/// process boundary the workspace's clippy rule allows.
#[allow(clippy::disallowed_methods)]
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
}

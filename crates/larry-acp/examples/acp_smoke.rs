//! A live ACP smoke run: spawn a provider, initialize, open a session, send one prompt, print
//! every event in order until the turn's stop reason arrives.
//!
//! ```text
//! cargo run -p larry-acp --example acp_smoke -- [provider] [cwd] [prompt] [session-to-load] [--cancel=MS]
//! ```
//!
//! `provider` is a registry id (`opencode`, `gemini`, `vibe`, …); `cwd` defaults to
//! `target/acp-sandbox` under the workspace root, created if missing. A fourth argument replays
//! that session with `session/load` instead of `session/new`. `--cancel=MS` sends `session/cancel`
//! that many milliseconds into the turn.
//!
//! The output is deliberately exact rather than pretty: the agent's whole `initialize` capability
//! tree, the session's modes and config options, and every `session/update` with its sequence
//! number, because the order of those updates is what a UI has to render. Permission requests are
//! auto-approved narrowly (`allow_once`, else `allow_always`).

use std::process::ExitCode;
use std::time::{Duration, Instant};

use larry_acp::schema::{
    ContentBlock, PermissionOptionKind, SessionConfigKind, SessionConfigSelectOptions,
    SessionId, SessionUpdate, TextContent,
};
use larry_acp::{AcpClient, AcpEvent, ClientInfo, providers};

/// How long the whole run may take: a cold, plugin-heavy agent can take a minute to answer.
const RUN_DEADLINE: Duration = Duration::from_secs(300);

fn main() -> ExitCode {
    let (flags, positional): (Vec<String>, Vec<String>) = std::env::args()
        .skip(1)
        .filter(|arg| !arg.is_empty())
        .partition(|arg| arg.starts_with("--"));
    let cancel_after = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--cancel="))
        .and_then(|millis| millis.parse::<u64>().ok())
        .map(Duration::from_millis);
    let mut args = positional.into_iter();
    let id = args.next().unwrap_or_else(|| "opencode".to_string());
    let cwd = args.next().unwrap_or_else(|| {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        workspace
            .join("target")
            .join("acp-sandbox")
            .display()
            .to_string()
    });
    let prompt = args
        .next()
        .unwrap_or_else(|| "Reply with exactly: pong".to_string());
    let load = args.next();

    match run(&id, &cwd, &prompt, load.as_deref(), cancel_after) {
        Ok(()) => ExitCode::SUCCESS,
        Err(detail) => {
            eprintln!("acp_smoke: {detail}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    id: &str,
    cwd: &str,
    prompt: &str,
    load: Option<&str>,
    cancel_after: Option<Duration>,
) -> Result<(), String> {
    std::fs::create_dir_all(cwd).map_err(|error| format!("cannot create {cwd}: {error}"))?;
    let cwd = std::path::Path::new(cwd)
        .canonicalize()
        .map_err(|error| format!("cannot resolve {cwd}: {error}"))?;

    let spec = providers::detect(id, None).map_err(|error| error.to_string())?;
    section("provider");
    println!("resolved    {}", spec.command_line());
    println!(
        "launch      {}",
        providers::command_line(id).unwrap_or_else(|| "?".to_string())
    );
    match providers::known(id).map(|known| known.verification) {
        Some(providers::Verification::Verified { version }) => {
            println!("verified    yes, against {version}");
        }
        Some(providers::Verification::Assumed { reason }) => println!("verified    no: {reason}"),
        None => {}
    }
    println!("cwd         {}", cwd.display());

    let (client, events) =
        AcpClient::spawn(spec.cwd(cwd.clone()), ClientInfo::new("larry-learn", "0.1.0"))
            .map_err(|error| error.to_string())?;

    let outcome = client.initialize().map_err(|error| error.to_string())?;
    print_initialize(&outcome);

    let opened = match load {
        Some(existing) => {
            println!("loading     {existing}");
            client.load_session(existing.to_string(), cwd.clone(), Vec::new())
        }
        None => client.new_session(cwd.clone(), Vec::new()),
    };
    let session = match opened {
        Ok(session) => session,
        Err(error) => {
            println!("session     FAILED: {error}");
            section("events (drained before shutdown)");
            drain(&client, &events, Instant::now(), None, None, None);
            client.shutdown();
            return Err(error.to_string());
        }
    };
    print_session(&session);

    let handle = client
        .prompt(
            session.session_id.clone(),
            vec![ContentBlock::Text(TextContent::new(prompt))],
        )
        .map_err(|error| error.to_string())?;
    section("turn");
    println!(
        "prompt      turn {} as {} ({prompt:?})",
        handle.turn, handle.request_id
    );

    let cancel_at = cancel_after.map(|after| Instant::now() + after);
    let finished = drain(
        &client,
        &events,
        Instant::now() + RUN_DEADLINE,
        Some(handle.turn),
        Some(&session.session_id),
        cancel_at,
    );
    println!("state       {}", client.state().phase());
    let tail = client.stderr_tail();
    if !tail.trim().is_empty() {
        section("agent stderr (tail)");
        for line in tail.lines().rev().take(10).collect::<Vec<_>>().into_iter().rev() {
            println!("{line}");
        }
    }
    client.shutdown();
    match finished {
        Some(reason) => {
            println!("stop        {reason}");
            Ok(())
        }
        None => Err("no stop reason before the deadline".to_string()),
    }
}

fn section(name: &str) {
    println!();
    println!("=== {name} ===");
}

fn print_initialize(outcome: &larry_acp::InitializeOutcome) {
    let caps = &outcome.agent_capabilities;
    section("initialize response");
    println!("protocol    v{}", outcome.protocol_version);
    match &outcome.agent_info {
        Some(info) => println!(
            "agent       {} {} {}",
            info.name,
            info.version,
            info.title.clone().unwrap_or_default()
        ),
        None => println!("agent       (none sent)"),
    }
    println!("loadSession {}", caps.load_session);
    let session = &caps.session_capabilities;
    println!(
        "session     list={} resume={} close={} delete={} additionalDirectories={} systemPrompt={}",
        session.list.is_some(),
        session.resume.is_some(),
        session.close.is_some(),
        session.delete.is_some(),
        session.additional_directories.is_some(),
        session.system_prompt.is_some(),
    );
    let prompt_caps = &caps.prompt_capabilities;
    println!(
        "prompt      image={} audio={} embeddedContext={}",
        prompt_caps.image, prompt_caps.audio, prompt_caps.embedded_context
    );
    println!(
        "mcp         http={} sse={}",
        caps.mcp_capabilities.http, caps.mcp_capabilities.sse
    );
    println!("auth        logout={}", caps.auth.logout.is_some());
    if outcome.auth_methods.is_empty() {
        println!("authMethods (none)");
    } else {
        println!("authMethods");
        for method in &outcome.auth_methods {
            println!(
                "  - {} {:?} {}",
                method.id(),
                method.name(),
                method.description().unwrap_or_default()
            );
        }
    }
    println!("capabilities {caps:#?}");
}

fn print_session(session: &larry_acp::SessionMeta) {
    section("session");
    println!("id          {}", session.session_id);
    println!("cwd         {}", session.cwd.display());
    match &session.modes {
        Some(modes) => {
            println!("modes       current={}", modes.current_mode_id);
            for mode in &modes.available_modes {
                println!(
                    "  - {} {:?} {}",
                    mode.id,
                    mode.name,
                    mode.description.clone().unwrap_or_default()
                );
            }
        }
        None => println!("modes       (none offered)"),
    }
    match &session.config_options {
        Some(options) => {
            println!("configOptions {}", options.len());
            for option in options {
                let kind = match &option.kind {
                    SessionConfigKind::Select(select) => {
                        let choices = match &select.options {
                            SessionConfigSelectOptions::Ungrouped(choices) => choices.len(),
                            SessionConfigSelectOptions::Grouped(groups) => {
                                groups.iter().map(|group| group.options.len()).sum()
                            }
                            _ => 0,
                        };
                        format!("select current={} choices={choices}", select.current_value)
                    }
                    SessionConfigKind::Boolean(boolean) => {
                        format!("boolean current={}", boolean.current_value)
                    }
                    _ => "other".to_string(),
                };
                println!(
                    "  - id={} name={:?} category={:?} {kind}",
                    option.id, option.name, option.category
                );
            }
        }
        None => println!("configOptions (none offered)"),
    }
}

/// Print events, numbered, until the turn ends, the process exits, or the deadline passes.
fn drain(
    client: &AcpClient,
    events: &std::sync::mpsc::Receiver<AcpEvent>,
    deadline: Instant,
    turn: Option<u64>,
    session_id: Option<&SessionId>,
    cancel_at: Option<Instant>,
) -> Option<String> {
    let mut answer = String::new();
    let mut cancelled = false;
    let mut seq = 0_u32;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        if let Some(at) = cancel_at
            && !cancelled
            && now >= at
        {
            match session_id {
                Some(session_id) => {
                    println!("cancel      session/cancel for {session_id}");
                    if let Err(error) = client.cancel(session_id.clone()) {
                        println!("cancel      failed: {error}");
                    }
                }
                None => println!("cancel      no session to cancel"),
            }
            cancelled = true;
        }
        let wait = (deadline - now).min(Duration::from_millis(200));
        match events.recv_timeout(wait) {
            Ok(event) => {
                seq += 1;
                print_event(seq, &event, client, &mut answer);
                if let AcpEvent::PromptFinished {
                    turn: finished_turn,
                    stop_reason,
                    ..
                } = &event
                    && turn.is_none_or(|turn| turn == *finished_turn)
                {
                    println!();
                    println!("answer      {answer:?}");
                    return Some(format!("{stop_reason:?}"));
                }
                if let AcpEvent::ProcessExited { .. } = event {
                    return None;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn print_event(seq: u32, event: &AcpEvent, client: &AcpClient, answer: &mut String) {
    match event {
        AcpEvent::SessionUpdate { update, .. } => {
            println!("[{seq:>3}] {}", larry_acp::update_kind(update));
            match update {
                SessionUpdate::AgentMessageChunk(chunk)
                | SessionUpdate::AgentThoughtChunk(chunk)
                | SessionUpdate::UserMessageChunk(chunk) => {
                    match &chunk.content {
                        ContentBlock::Text(text) => {
                            if matches!(update, SessionUpdate::AgentMessageChunk(_)) {
                                answer.push_str(&text.text);
                            }
                            println!("      text {:?}", text.text);
                        }
                        other => println!("      content {}", block_kind(other)),
                    }
                }
                SessionUpdate::ToolCall(call) => {
                    println!(
                        "      id={} title={:?} kind={:?} status={:?} locations={}",
                        call.tool_call_id,
                        call.title,
                        call.kind,
                        call.status,
                        call.locations.len()
                    );
                    for content in &call.content {
                        println!("      content {}", tool_content_kind(content));
                    }
                }
                SessionUpdate::ToolCallUpdate(update) => {
                    println!(
                        "      id={} fields={:?}",
                        update.tool_call_id, update.fields
                    );
                }
                SessionUpdate::Plan(plan) => {
                    for entry in &plan.entries {
                        println!(
                            "      {:?} {:?} {}",
                            entry.status, entry.priority, entry.content
                        );
                    }
                }
                SessionUpdate::AvailableCommandsUpdate(commands) => {
                    let names = commands
                        .available_commands
                        .iter()
                        .map(|command| command.name.clone())
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("      count={} {names}", commands.available_commands.len());
                }
                SessionUpdate::CurrentModeUpdate(current) => {
                    println!("      current_mode_id={}", current.current_mode_id);
                }
                SessionUpdate::ConfigOptionUpdate(update) => {
                    for option in &update.config_options {
                        println!("      id={} name={:?}", option.id, option.name);
                    }
                }
                SessionUpdate::UsageUpdate(usage) => println!("      {usage:?}"),
                SessionUpdate::SessionInfoUpdate(info) => println!("      {info:?}"),
                _ => {}
            }
        }
        AcpEvent::PermissionRequest {
            request_id,
            request,
        } => {
            println!("[{seq:>3}] permission_request  id={request_id} tool={} options={:?}",
                request.tool_call.tool_call_id,
                request
                    .options
                    .iter()
                    .map(|option| format!("{}:{:?}", option.option_id, option.kind))
                    .collect::<Vec<_>>()
            );
            let allow = [PermissionOptionKind::AllowOnce, PermissionOptionKind::AllowAlways]
                .iter()
                .find_map(|kind| {
                    request
                        .options
                        .iter()
                        .find(|option| option.kind == *kind)
                        .map(|option| option.option_id.clone())
                });
            let result = match allow {
                Some(option_id) => client.allow(request_id.clone(), option_id),
                None => client.deny(request_id.clone()),
            };
            match result {
                Ok(()) => println!("      answered"),
                Err(error) => println!("      answer failed: {error}"),
            }
        }
        AcpEvent::PromptFinished {
            turn,
            stop_reason,
            session_id,
        } => println!("[{seq:>3}] prompt_finished turn={turn} session={session_id} stop={stop_reason:?}"),
        AcpEvent::ProcessExited { code, .. } => {
            println!("[{seq:>3}] process_exited code={code:?}")
        }
        AcpEvent::ProtocolError { detail } => {
            println!("[{seq:>3}] protocol_error {detail}")
        }
    }
}

fn block_kind(block: &ContentBlock) -> &'static str {
    match block {
        ContentBlock::Text(_) => "text",
        ContentBlock::Image(_) => "image",
        ContentBlock::Audio(_) => "audio",
        ContentBlock::ResourceLink(_) => "resource_link",
        ContentBlock::Resource(_) => "resource",
        _ => "other",
    }
}

fn tool_content_kind(content: &larry_acp::schema::ToolCallContent) -> &'static str {
    use larry_acp::schema::ToolCallContent;
    match content {
        ToolCallContent::Content(_) => "content",
        ToolCallContent::Diff(_) => "diff",
        ToolCallContent::Terminal(_) => "terminal",
        _ => "other",
    }
}

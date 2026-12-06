//! The preamble: a compact plain-text recap of a stored session.
//!
//! `session/load` is optional in ACP and several agents do not implement it (§7 lists what was
//! observed), so reopening a session falls back to seeding the agent's context with a short recap
//! of what was said (`BACKEND_SEAM.md` §3.5 "preamble replay"). The recap is folded from the same
//! events the timeline shows, keeps the last few exchanges and drops the middle when it grows long,
//! because it is spending the agent's context to buy continuity, not replaying a transcript.

use serde_json::Value;

/// How many of the last exchanges the recap keeps before it is cut short.
pub const TURNS: usize = 6;

/// Roughly how many characters of the transcript the recap spends.
pub const BUDGET: usize = 2400;

/// How much of one message it quotes.
const PER_MESSAGE: usize = 400;

/// The recap of `messages` (a folded transcript, oldest first) for a session titled `title`.
pub fn preamble(title: &str, messages: &[Value]) -> String {
    let mut turns: Vec<(bool, String)> = Vec::new();
    for message in messages {
        let Some((from_learner, said)) = exchange(message) else { continue };
        let said = said.trim();
        if said.is_empty() {
            continue;
        }
        turns.push((from_learner, shorten(said)));
    }
    // Keep the tail: the newest exchanges are what the next turn builds on.
    while turns.len() > TURNS {
        turns.remove(0);
    }
    let mut used = 0;
    let mut kept: Vec<String> = Vec::new();
    for (from_learner, said) in turns.iter().rev() {
        let line = format!("{}: {said}", if *from_learner { "Learner" } else { "Larry" });
        if used + line.len() > BUDGET && !kept.is_empty() {
            break;
        }
        used += line.len();
        kept.push(line);
    }
    kept.reverse();
    let title = title.trim();
    let mut out = String::new();
    if !title.is_empty() {
        out.push_str(&format!("Session recap: \"{title}\".\n"));
    } else {
        out.push_str("Session recap.\n");
    }
    out.push_str("The learner sees their own transcript; this is only what you said before it.\n");
    if kept.is_empty() {
        out.push_str("Nothing was said yet.\n");
        return out;
    }
    for line in kept {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// One message as a line of the recap: `(from the learner, what it says)`.
fn exchange(message: &Value) -> Option<(bool, String)> {
    match message["type"].as_str()? {
        "user" => Some((true, message["text"].as_str().unwrap_or_default().to_owned())),
        "assistant" => {
            // Only what the agent said out loud: its reasoning stays its own, and a tool call is
            // work rather than conversation.
            let said: Vec<&str> = message["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect();
            let joined = said.join("\n");
            Some((false, joined))
        }
        "compaction" => {
            let summary = message["summary"].as_str().unwrap_or_default();
            (!summary.is_empty()).then(|| (false, summary.to_owned()))
        }
        _ => None,
    }
}

/// The start and end of something long, so one lecture cannot eat the budget.
fn shorten(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= PER_MESSAGE {
        return flat;
    }
    let head: String = flat.chars().take(PER_MESSAGE / 2).collect();
    let tail: String = flat.chars().rev().take(PER_MESSAGE / 2).collect::<Vec<_>>().into_iter().rev().collect();
    format!("{head} … {tail}")
}

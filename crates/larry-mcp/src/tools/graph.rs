//! `learn_graph_add`: the subject's knowledge graph — propositions and the reasoning chains between
//! them, appended to `graph/propositions.jsonl` and `graph/chains.jsonl`.

use larry_library::{Chain, Proposition, paths};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Arguments, ArgumentsMap, Ctx, Reply, Tool};
use crate::error::{Error, Result};

pub const TOOL: Tool = Tool {
    name: "learn_graph_add",
    title: "Add to the knowledge graph",
    description: "Extract what the lesson established into the subject's knowledge graph: a \
                  `proposition` is one claim worth carrying forward (`text`, with `sources` when they \
                  exist); a `chain` is reasoning over it (`premises` = proposition ids, `conclusion` = \
                  the proposition id they support). Add propositions before the chains that use them; \
                  ids default from the text, and an id already in the graph is refused. Do this after \
                  a lesson, from what the learner actually established — not from what you said.",
    schema,
    run,
    read_only: false,
};

fn schema() -> Value {
    super::schema_of::<Args>()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchProposition {
    #[serde(default)]
    id: Option<String>,
    text: String,
    #[serde(default)]
    sources: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchChain {
    #[serde(default)]
    id: Option<String>,
    premises: Vec<String>,
    conclusion: String,
    #[serde(default)]
    sources: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Args {
    /// proposition | chain (optional when passing batch `propositions` / `chains`).
    #[serde(default)]
    kind: Option<String>,
    /// Stable id; defaults from the text or the conclusion.
    #[serde(default)]
    id: Option<String>,
    /// The claim, for kind proposition.
    #[serde(default)]
    text: Option<String>,
    /// Locators of the sources that support it.
    #[serde(default)]
    sources: Vec<String>,
    /// Proposition ids that are the premises, for kind chain.
    #[serde(default)]
    premises: Vec<String>,
    /// The proposition id the premises lead to, for kind chain.
    #[serde(default)]
    conclusion: Option<String>,
    /// Batch propositions to append in one call (mirrors `larry.graph.add`).
    #[serde(default)]
    propositions: Vec<BatchProposition>,
    /// Batch chains to append in one call (may cite propositions added in the same batch).
    #[serde(default)]
    chains: Vec<BatchChain>,
}

impl Arguments for Args {
    const TOOL: &'static str = "learn_graph_add";
}

fn run(ctx: &Ctx, arguments: &ArgumentsMap) -> Result<Reply> {
    let args = Args::parse(arguments)?;
    let subject = ctx.subject()?;
    let graph = subject.graph().map_err(|e| Error::tool("learn_graph_add", e))?;
    if !args.propositions.is_empty() || !args.chains.is_empty() {
        return run_batch(&subject, &graph, &args.propositions, &args.chains);
    }
    let kind = args.kind.as_deref().unwrap_or_default().trim().to_ascii_lowercase();
    match kind.as_str() {
        "proposition" | "claim" => {
            let text = args
                .text
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| Error::new("learn_graph_add: kind `proposition` needs `text`, the claim itself"))?;
            let id = match &args.id {
                Some(id) => paths::safe_id(id),
                None => short_id("prop", text),
            };
            if graph.propositions.iter().any(|item| item.id == id) {
                return Err(Error::new(format!(
                    "learn_graph_add: proposition `{id}` is already in the graph; pass a distinct `id`, or reuse that id when citing it in a chain"
                )));
            }
            let mut proposition = Proposition::new(&id, text);
            for source in &args.sources {
                proposition = proposition.from_source(source.clone());
            }
            let added = subject
                .append_propositions(std::slice::from_ref(&proposition))
                .map_err(|e| Error::tool("learn_graph_add", e))?;
            let graph = subject.graph().map_err(|e| Error::tool("learn_graph_add", e))?;
            Ok(Reply::json(json!({
                "kind": "proposition",
                "id": proposition.id,
                "added": added,
                "counts": { "propositions": graph.propositions.len(), "chains": graph.chains.len() },
            })))
        }
        "chain" | "reasoning" => {
            let conclusion = args
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| {
                    Error::new("learn_graph_add: kind `chain` needs `conclusion`, the proposition id the premises support")
                })?;
            if args.premises.is_empty() {
                return Err(Error::new(
                    "learn_graph_add: kind `chain` needs `premises`, the proposition ids it reasons from",
                ));
            }
            if !graph.propositions.iter().any(|item| item.id == conclusion) {
                return Err(Error::new(format!(
                    "learn_graph_add: conclusion `{conclusion}` is not a proposition yet; add it first (kind proposition)"
                )));
            }
            for premise in &args.premises {
                if !graph.propositions.iter().any(|item| &item.id == premise) {
                    return Err(Error::new(format!(
                        "learn_graph_add: premise `{premise}` is not a proposition yet; add it first (kind proposition)"
                    )));
                }
            }
            let id = match &args.id {
                Some(id) => paths::safe_id(id),
                None => short_id("chain", conclusion),
            };
            if graph.chains.iter().any(|item| item.id == id) {
                return Err(Error::new(format!(
                    "learn_graph_add: chain `{id}` is already in the graph; pass a distinct `id`"
                )));
            }
            let mut chain = Chain::new(&id, conclusion);
            for premise in &args.premises {
                chain = chain.with_premise(premise.clone());
            }
            for source in &args.sources {
                chain.sources.push(source.clone());
            }
            let added = subject
                .append_chains(std::slice::from_ref(&chain))
                .map_err(|e| Error::tool("learn_graph_add", e))?;
            let graph = subject.graph().map_err(|e| Error::tool("learn_graph_add", e))?;
            Ok(Reply::json(json!({
                "kind": "chain",
                "id": chain.id,
                "premises": chain.premises,
                "conclusion": chain.conclusion,
                "added": added,
                "counts": { "propositions": graph.propositions.len(), "chains": graph.chains.len() },
            })))
        }
        other => Err(Error::new(format!(
            "learn_graph_add: pass `kind` (`proposition` or `chain`) or batch `propositions`/`chains` (got `{other}`)"
        ))),
    }
}

fn run_batch(
    subject: &larry_library::Subject,
    graph: &larry_library::Graph,
    props_in: &[BatchProposition],
    chains_in: &[BatchChain],
) -> Result<Reply> {
    let mut known_props: std::collections::HashSet<String> =
        graph.propositions.iter().map(|item| item.id.clone()).collect();
    let mut known_chains: std::collections::HashSet<String> =
        graph.chains.iter().map(|item| item.id.clone()).collect();

    let mut new_props = Vec::with_capacity(props_in.len());
    for item in props_in {
        let text = item.text.trim();
        if text.is_empty() {
            return Err(Error::new("learn_graph_add: every proposition in `propositions` needs non-empty `text`"));
        }
        let id = match &item.id {
            Some(id) => paths::safe_id(id),
            None => short_id("prop", text),
        };
        if !known_props.insert(id.clone()) {
            return Err(Error::new(format!(
                "learn_graph_add: proposition `{id}` is already in the graph or duplicated in this batch"
            )));
        }
        let mut proposition = Proposition::new(&id, text);
        for source in &item.sources {
            proposition = proposition.from_source(source.clone());
        }
        new_props.push(proposition);
    }

    let mut new_chains = Vec::with_capacity(chains_in.len());
    for item in chains_in {
        let conclusion = item.conclusion.trim();
        if conclusion.is_empty() || item.premises.is_empty() {
            return Err(Error::new(
                "learn_graph_add: every chain in `chains` needs non-empty `premises` and `conclusion`",
            ));
        }
        if !known_props.contains(conclusion) {
            return Err(Error::new(format!(
                "learn_graph_add: conclusion `{conclusion}` is not a known proposition; include it in `propositions` first"
            )));
        }
        for premise in &item.premises {
            if !known_props.contains(premise) {
                return Err(Error::new(format!(
                    "learn_graph_add: premise `{premise}` is not a known proposition; include it in `propositions` first"
                )));
            }
        }
        let id = match &item.id {
            Some(id) => paths::safe_id(id),
            None => short_id("chain", conclusion),
        };
        if !known_chains.insert(id.clone()) {
            return Err(Error::new(format!(
                "learn_graph_add: chain `{id}` is already in the graph or duplicated in this batch"
            )));
        }
        let mut chain = Chain::new(&id, conclusion);
        for premise in &item.premises {
            chain = chain.with_premise(premise.clone());
        }
        for source in &item.sources {
            chain.sources.push(source.clone());
        }
        new_chains.push(chain);
    }

    let added_props = if new_props.is_empty() {
        0
    } else {
        subject
            .append_propositions(&new_props)
            .map_err(|e| Error::tool("learn_graph_add", e))?
    };
    let added_chains = if new_chains.is_empty() {
        0
    } else {
        subject
            .append_chains(&new_chains)
            .map_err(|e| Error::tool("learn_graph_add", e))?
    };
    let updated = subject.graph().map_err(|e| Error::tool("learn_graph_add", e))?;
    Ok(Reply::json(json!({
        "kind": "batch",
        "added_propositions": added_props,
        "added_chains": added_chains,
        "propositions": new_props.iter().map(|p| &p.id).collect::<Vec<_>>(),
        "chains": new_chains.iter().map(|c| &c.id).collect::<Vec<_>>(),
        "counts": { "propositions": updated.propositions.len(), "chains": updated.chains.len() },
    })))
}

/// `prop-<slug>`, kept short enough for a readable id.
fn short_id(prefix: &str, text: &str) -> String {
    let slug = paths::slugify(text);
    let short: String = slug.chars().take(40).collect();
    format!("{prefix}-{short}")
}

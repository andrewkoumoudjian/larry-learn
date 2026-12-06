//! `larry.graph.*`: the subject's knowledge graph — what the lessons established, and how.
//!
//! `graph.jsonl` predates subskill tagging: a `Proposition` has an id, a text and its source
//! locators. So a tag is written as one more locator, `subskill:<id>`, and lifted back out of every
//! answer this module gives: a line's `sources` are its citations only, and the subskills it is filed
//! under come back as clean ids in `subskills` (the first also in `subskill`, which `larry.d.ts`
//! declares), never as a prefixed source a caller could paste back into `graph.add` and double.
//!
//! A line a direct MCP tool tagged with the bare id — `sources: ["moves"]`, no prefix — reads the same
//! way: it matches `graph.query({ subskill })` and its id is lifted out of `sources` too, so nothing
//! filed that way is silently missed. That keeps `learn_graph_add` reading the same files unchanged.
//! When `Proposition` grows a `subskill` field, only this module changes.

use larry_library::{Chain, Proposition, SkillMap, paths};
use psychoscript::HostValue;
use serde_json::{Value, json};

use crate::api::known_subskill;
use crate::host::LarryHost;
use crate::refusal::{Args, Refused, field_str, field_strings};

/// The prefix that tags a graph line with the subskill it belongs to.
const TAG: &str = "subskill:";

/// Appends propositions and chains in one batch, tagged to subskill ids the map actually has.
pub fn add(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let batch = Args::object("graph.add", args)?;
    let subject = host.subject()?;
    let graph = subject.graph()?;
    let map = objective_map(host)?;
    let drafts = batch.get_objects("propositions")?;
    let chains = batch.get_objects("chains")?;
    if drafts.is_empty() && chains.is_empty() {
        return Err(Refused::rule(
            "graph.add",
            "the batch is empty: it needs `propositions`, `chains`, or both",
        ));
    }

    let mut propositions: Vec<Proposition> = Vec::new();
    let mut ids: Vec<String> = graph.propositions.iter().map(|item| item.id.clone()).collect();
    for (index, draft) in drafts.iter().enumerate() {
        let origin = format!("graph.add[proposition {}]", index + 1);
        let text = match field_str(draft, "text") {
            Some(text) => text,
            None => return Err(Refused::rule(&origin, "`text` is required")),
        };
        let id = field_str(draft, "id")
            .map(|raw| paths::safe_id(&raw))
            .unwrap_or_else(|| format!("prop-{}", paths::slugify(&text)));
        let subskill = field_str(draft, "subskill");
        if let Some(subskill) = subskill.as_deref() {
            known_subskill(&map, subskill, &origin)?;
        }
        let mut proposition = Proposition::new(&id, &text);
        for source in field_strings(draft, "sources") {
            proposition.sources.push(source);
        }
        if let Some(subskill) = subskill {
            let tag = format!("{TAG}{subskill}");
            if !proposition.sources.contains(&tag) {
                proposition.sources.push(tag);
            }
        }
        ids.push(id.clone());
        propositions.push(proposition);
    }

    let mut chain_items: Vec<Chain> = Vec::new();
    for (index, draft) in chains.iter().enumerate() {
        let origin = format!("graph.add[chain {}]", index + 1);
        let conclusion = match field_str(draft, "conclusion") {
            Some(conclusion) => conclusion,
            None => return Err(Refused::rule(&origin, "`conclusion` is required")),
        };
        for premise in field_strings(draft, "premises") {
            if !ids.iter().any(|id| id == &premise) {
                return Err(Refused::rule(
                    &origin,
                    format!("premise {premise:?} is not a proposition in the graph or in this batch"),
                )
                .hints(ids.iter().take(20).map(|id| format!("proposition: {id:?}"))));
            }
        }
        if !ids.iter().any(|id| id == &conclusion) {
            return Err(Refused::rule(
                &origin,
                format!("conclusion {conclusion:?} is not a proposition in the graph or in this batch"),
            )
            .hints(ids.iter().take(20).map(|id| format!("proposition: {id:?}"))));
        }
        let subskill = field_str(draft, "subskill");
        if let Some(subskill) = subskill.as_deref() {
            known_subskill(&map, subskill, &origin)?;
        }
        let id = field_str(draft, "id")
            .map(|raw| paths::safe_id(&raw))
            .unwrap_or_else(|| format!("chain-{}", paths::slugify(&conclusion)));
        let mut chain = Chain::new(&id, &conclusion);
        for premise in field_strings(draft, "premises") {
            chain.premises.push(premise);
        }
        for source in field_strings(draft, "sources") {
            chain.sources.push(source);
        }
        if let Some(subskill) = subskill {
            let tag = format!("{TAG}{subskill}");
            if !chain.sources.contains(&tag) {
                chain.sources.push(tag);
            }
        }
        chain_items.push(chain);
    }

    let before: Vec<String> = graph
        .propositions
        .iter()
        .map(|item| item.id.clone())
        .chain(graph.chains.iter().map(|item| item.id.clone()))
        .collect();
    subject.append_propositions(&propositions)?;
    subject.append_chains(&chain_items)?;
    Ok(ack(&before, &propositions, &chain_items, &map))
}

/// The graph for one subskill: the propositions filed under it, and the chains that end in one.
pub fn query(host: &LarryHost, args: &[HostValue]) -> Result<Value, Refused> {
    let options = Args::object("graph.query", args)?;
    let subskill = options.need_str("subskill")?;
    let limit = options.get_uint("limit", 50, (1, 200));
    let map = objective_map(host)?;
    known_subskill(&map, &subskill, "graph.query")?;
    let graph = host.subject()?.graph()?;
    let filed: Vec<&str> = graph
        .propositions
        .iter()
        .filter(|item| filed_under(&item.sources, &subskill, &map))
        .map(|item| item.id.as_str())
        .collect();
    let propositions: Vec<Value> = graph
        .propositions
        .iter()
        .filter(|item| filed_under(&item.sources, &subskill, &map))
        .take(limit)
        .map(|item| proposition_json(item, &map))
        .collect();
    let chains: Vec<Value> = graph
        .chains
        .iter()
        .filter(|chain| {
            filed_under(&chain.sources, &subskill, &map)
                || filed.iter().any(|id| *id == chain.conclusion)
        })
        .take(limit)
        .map(|chain| chain_json(chain, &map))
        .collect();
    Ok(json!({
        "subskill": subskill,
        "propositions": propositions,
        "chains": chains,
        "total": graph.propositions.len(),
    }))
}

/// The active objective's map: subskill ids are per objective, so a tag has to be checked against one.
fn objective_map(host: &LarryHost) -> Result<larry_library::SkillMap, Refused> {
    Ok(host.objective(None)?.skill_map()?)
}

/// One proposition, with the subskill tags lifted out of its citations.
fn proposition_json(proposition: &Proposition, map: &SkillMap) -> Value {
    let subskills = subskills_of(&proposition.sources, map);
    let subskill = subskills.first().cloned();
    json!({
        "id": proposition.id,
        "text": proposition.text,
        "sources": citations(&proposition.sources, map),
        "subskills": subskills,
        "subskill": subskill,
        "created": proposition.created,
    })
}

/// One chain, same treatment.
fn chain_json(chain: &Chain, map: &SkillMap) -> Value {
    let subskills = subskills_of(&chain.sources, map);
    let subskill = subskills.first().cloned();
    json!({
        "id": chain.id,
        "premises": chain.premises,
        "conclusion": chain.conclusion,
        "sources": citations(&chain.sources, map),
        "subskills": subskills,
        "subskill": subskill,
    })
}

/// What the batch wrote, item by item: an id already in the graph, or twice in the batch, is skipped.
fn ack(before: &[String], propositions: &[Proposition], chains: &[Chain], map: &SkillMap) -> Value {
    let mut seen: Vec<String> = before.to_vec();
    let mut added = 0usize;
    let mut skipped = 0usize;
    let mut proposition_rows: Vec<Value> = Vec::with_capacity(propositions.len());
    for item in propositions {
        let fresh = !seen.contains(&item.id);
        if fresh {
            seen.push(item.id.clone());
            added += 1;
        } else {
            skipped += 1;
        }
        proposition_rows.push(json!({
            "id": item.id,
            "subskill": subskills_of(&item.sources, map).first(),
            "added": fresh,
        }));
    }
    let mut chain_rows: Vec<Value> = Vec::with_capacity(chains.len());
    for item in chains {
        let fresh = !seen.contains(&item.id);
        if fresh {
            seen.push(item.id.clone());
            added += 1;
        } else {
            skipped += 1;
        }
        chain_rows.push(json!({
            "id": item.id,
            "subskill": subskills_of(&item.sources, map).first(),
            "added": fresh,
        }));
    }
    json!({
        "propositions": proposition_rows,
        "chains": chain_rows,
        "added": added,
        "skipped": skipped,
    })
}

/// Whether a line is filed under `subskill`: tagged `subskill:<id>`, or carrying the bare id because a
/// direct tool wrote the tag without its prefix.
fn filed_under(sources: &[String], subskill: &str, map: &SkillMap) -> bool {
    subskills_of(sources, map).iter().any(|id| id == subskill)
}

/// The subskills a line is filed under, as clean ids and once each: every `subskill:<id>` tag, and any
/// source that is itself a subskill id in the map.
fn subskills_of(sources: &[String], map: &SkillMap) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for source in sources {
        let id = source
            .strip_prefix(TAG)
            .filter(|id| !id.is_empty())
            .or_else(|| map.subskill(source).map(|_| source.as_str()));
        if let Some(id) = id
            && !out.iter().any(|seen| seen == id)
        {
            out.push(id.to_owned());
        }
    }
    out
}

/// A line's real citations: the locators, with the subskill tags taken back out — both the
/// `subskill:<id>` form and a bare subskill id a direct tool wrote in its place — so a caller can hand
/// `sources` straight back to `graph.add` without doubling a prefix.
fn citations(sources: &[String], map: &SkillMap) -> Vec<String> {
    sources
        .iter()
        .filter(|source| !source.starts_with(TAG) && map.subskill(source).is_none())
        .cloned()
        .collect()
}

//! One shape for the two worlds behind `/api/*`: the OpenCode server the app was built for, and an
//! ACP agent whose backend answers the same paths in the same shape (`docs/larry/BACKEND_SEAM.md`
//! §3.3, §3.4, §7).
//!
//! §7's live runs settle the order. OpenCode offers **no** `modes`: its mode and its model are
//! `SessionConfigOption` entries, so config options are read first, then
//! `SessionModeState.availableModes`, and when the agent offers neither, Larry's own pedagogical
//! modes fill the agent picker so it is never empty (`/api/agent`, §3.3). A mode is an agent row
//! the way OpenCode's agents are: `packages/app/src/providers/models/select-dialog.tsx` draws both
//! as a name and one line under it.
//!
//! A config value is opaque on this side, so a model's value id carries `provider:id[:variant]`
//! (§4 WP-D risk 2) and is split back here, which keeps `Model::key = "provider:id"` and
//! [`ModelRef`] round-tripping. Rows that name their provider separately — OpenCode's own
//! `/api/model` — are left alone: only an id that carries a provider is split.

use std::collections::{HashMap, HashSet};

use opencode_kit::model::{Model, ModelRef, capitalize};
use serde_json::Value;

use super::{AgentSource, speed};

/// Larry's own pedagogical modes: id, the name its picker row shows, and the line under it
/// (`larry-pedagogy`'s `Mode::{id, id's label, description}`, `crates/larry-pedagogy/src/lib.rs:69-110`).
/// Mirrored rather than depended on: `session-view` is an embeddable crate below the larry layer.
const PEDAGOGY: [(&str, &str, &str); 7] = [
    ("learn", "Learn", "Socratic tutoring: one question at a time, telling kept rare."),
    ("review", "Review", "Spaced, unannounced re-tests; weak subskills drilled to target."),
    ("practice", "Practice", "Problems where the needed idea is not named first."),
    ("diagnose", "Diagnose", "Measure only: the short diagnostic, then the map."),
    ("assess", "Assess", "The final mixed assessment; no feedback until the end."),
    ("design_curriculum", "Design curriculum", "Draft a curriculum; nothing is active until approved."),
    ("ask", "Ask", "Plain answers, no tutoring loop."),
];

/// The agent picker's rows, whichever world named them.
#[derive(Default)]
pub(super) struct AgentRows {
    pub ids: Vec<String>,
    /// Each agent's own name (`SessionMode.name`, `/api/agent`'s `name`).
    pub labels: HashMap<String, String>,
    /// The one line under it (`SessionMode.description`).
    pub notes: HashMap<String, String>,
    /// The model each agent or mode names (`/api/agent`'s `model`, a mode's `_meta.model`).
    pub models: HashMap<String, ModelRef>,
    /// The world's own rows, or Larry's seeded modes.
    pub source: AgentSource,
}

/// `/api/agent`: the world's agents or modes (`configOptions` first, then `availableModes`), else
/// Larry's pedagogical modes, so the picker is never empty (§3.3, §7).
pub(super) fn agents(v: &Value) -> AgentRows {
    let mut out = AgentRows::default();
    for row in rows(v) {
        // §7: OpenCode names no `modes` — its mode is a `configOptions` entry — so an option's own
        // choices are read first, and they are the agent picker's rows.
        if is_option(row) {
            for choice in row["options"].as_array().into_iter().flatten() {
                let Some(id) = choice["value"].as_str().filter(|id| !id.is_empty()) else { continue };
                if out.ids.iter().any(|seen| seen == id) {
                    continue;
                }
                out.labels.extend(choice["name"].as_str().filter(|name| !name.is_empty()).map(|name| (id.to_owned(), name.to_owned())));
                out.notes.extend(choice["description"].as_str().filter(|note| !note.is_empty()).map(|note| (id.to_owned(), note.to_owned())));
                out.ids.push(id.to_owned());
            }
            continue;
        }
        let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else { continue };
        if out.ids.iter().any(|seen| seen == id) {
            continue;
        }
        // OpenCode's `/api/agent` lists subagents and hidden agents too; the picker's is not theirs.
        if row["mode"].as_str() == Some("subagent") || row["hidden"].as_bool() == Some(true) {
            continue;
        }
        for (key, map) in [("name", &mut out.labels), ("description", &mut out.notes)] {
            if let Some(text) = row[key].as_str().filter(|text| !text.is_empty()) {
                map.insert(id.to_owned(), text.to_owned());
            }
        }
        // ACP keeps a mode's own model in its `_meta`; `/api/agent`'s row names it beside the rest.
        // A row that names none is left out, so an agent without a model still runs with the one a
        // session falls back to (`PickerHost::durable`).
        let model = at(row, &["model"])
            .or_else(|| at(row, &["_meta", "model"]))
            .map(|model| model_ref(model, &HashMap::new()))
            .filter(|model| !model.id.is_empty());
        if let Some(model) = model {
            out.models.insert(id.to_owned(), model);
        }
        out.ids.push(id.to_owned());
    }
    if out.ids.is_empty() {
        return seeded();
    }
    out.source = AgentSource::World;
    out
}

/// Larry's pedagogical modes as the picker's rows, for an agent that names no mode of its own: its
/// name and description are the doctrine's (`larry-pedagogy`), and they ride as the prompt's
/// preamble rather than as a provider mode (§7).
fn seeded() -> AgentRows {
    let mut out = AgentRows { source: AgentSource::Pedagogy, ..AgentRows::default() };
    for (id, label, note) in PEDAGOGY {
        out.labels.insert(id.to_owned(), label.to_owned());
        out.notes.insert(id.to_owned(), note.to_owned());
        out.ids.push(id.to_owned());
    }
    out
}

/// `/api/model`: one row per model either world offers.
///
/// A config-option set answers both the models and their efforts (§3.4): a `select` whose category
/// is the model's lists one row per choice, the way `/api/model` does in the HTTP world, and every
/// other select — a `thinking` or effort option — or a `boolean` toggle is the current model's
/// efforts, since that is what the effort picker lists. The mode's own option is the agent
/// picker's ([`agents`]), never an effort.
pub(super) fn models(v: &Value, names: &HashMap<String, String>, now: i64) -> Vec<Model> {
    let listed = rows(v);
    let mut out = classic(&listed, names, now);
    for (current, variants) in options(&listed, names, &mut out) {
        let key = current.map(|value| {
            let (provider, id, _) = value_parts(&value, "", names);
            format!("{provider}:{id}")
        });
        for model in out.iter_mut().filter(|model| key.as_deref().is_none_or(|key| model.key == key)) {
            model.variants = variants.clone();
        }
    }
    speed::settle(&mut out);
    out
}

/// Whether a `/api/model` entry is a `SessionConfigOption` rather than a model row: an option says
/// what it is about (`category`, or its `type`), where a model row names only its own ids.
fn is_option(v: &Value) -> bool {
    v.get("category").is_some() || v.get("type").is_some()
}

/// OpenCode's `/api/model` rows: one model each, with its variants, limits and capabilities.
fn classic(models: &[&Value], names: &HashMap<String, String>, now: i64) -> Vec<Model> {
    let listed: Vec<(&Value, String)> = models
        .iter()
        .filter(|v| !is_option(v))
        .filter(|v| v["enabled"].as_bool().unwrap_or(true) && v["status"].as_str() != Some("deprecated"))
        .map(|v| (*v, key_of(v, names)))
        .collect();
    let shown = shown(&listed, now);
    listed.iter().map(|(v, key)| model_row(v, key.clone(), !shown.contains(key), names)).collect()
}

/// One `/api/model` row as a [`Model`], with `provider:id[:variant]` split out of its id and its
/// own `variants` after that.
fn model_row(v: &Value, key: String, hidden: bool, names: &HashMap<String, String>) -> Model {
    let (provider, id, variant) = value_parts(&text(v, "id"), &text(v, "providerID"), names);
    let name = text(v, "name");
    let own = v["variants"].as_array().into_iter().flatten().filter_map(|x| x["id"].as_str().or(x.as_str()));
    Model {
        speed: speed::parse(&v["experimental"]["speed"]),
        hidden,
        free: is_free(v),
        latest: name.contains("(latest)"),
        inputs: super::inputs(v),
        tools: v["capabilities"]["tools"].as_bool().unwrap_or(false),
        group: names.get(&provider).cloned().unwrap_or_else(|| provider.clone()),
        name: name.replace("(latest)", "").trim().to_owned(),
        variants: std::iter::once(variant).filter(|v| !v.is_empty()).chain(own.map(str::to_owned)).collect(),
        key,
        id,
        provider,
    }
}

/// The config-option entries of a `/api/model` answer: a choice of theirs is a model, and anything
/// else they offer is an effort of the model the set names as current. Returns those efforts as
/// `(the value they belong to, the efforts)`, none for all models.
fn options(listed: &[&Value], names: &HashMap<String, String>, out: &mut Vec<Model>) -> Vec<(Option<String>, Vec<String>)> {
    let mut efforts = Vec::new();
    for v in listed.iter().filter(|v| is_option(v)) {
        let category = category(v);
        // The mode's option is the agent picker's, not an effort of the model's.
        if category.eq_ignore_ascii_case("mode") {
            continue;
        }
        let choices = v["options"].as_array().into_iter().flatten().filter_map(|choice| {
            let value = choice["value"].as_str().or(choice["valueID"].as_str())?;
            let name = choice["name"].as_str().or(choice["label"].as_str()).unwrap_or_default();
            Some((value.to_owned(), name.to_owned()))
        });
        let current = v["currentValue"].as_str().or(v["current"].as_str()).map(str::to_owned);
        if category.eq_ignore_ascii_case("model") {
            for (value, name) in choices {
                out.push(option_model(&value, &name, names));
            }
        } else if v["type"].as_str() == Some("boolean") {
            // A toggle offers its two states; the values the agent takes for them are the words.
            efforts.push((current, vec!["on".to_owned(), "off".to_owned()]));
        } else {
            let choices: Vec<String> = choices.map(|(value, _)| value).collect();
            if !choices.is_empty() {
                efforts.push((current, choices));
            }
        }
    }
    efforts
}

/// One choice of a model-category `select` as a [`Model`]: everything the answer doesn't say — what
/// it reads, whether it is free — is left out rather than guessed.
fn option_model(value: &str, name: &str, names: &HashMap<String, String>) -> Model {
    let (provider, id, variant) = value_parts(value, "", names);
    Model {
        key: format!("{provider}:{id}"),
        group: names.get(&provider).cloned().unwrap_or_else(|| provider.clone()),
        name: if name.is_empty() { capitalize(&id) } else { name.to_owned() },
        variants: std::iter::once(variant).filter(|v| !v.is_empty()).collect(),
        inputs: vec!["text".to_owned()],
        provider,
        id,
        speed: None,
        hidden: false,
        free: false,
        latest: false,
        tools: false,
    }
}

/// A model's value id split into `(provider, id, variant)`.
///
/// An ACP config value is opaque, so the backend encodes `provider:id:[variant]` in it (§4 WP-D
/// risk 2) and this splits it back; OpenCode's own rows name their provider separately and keep a
/// model id whole. A value with no provider of its own is a model of the row's provider.
pub(super) fn value_parts(value: &str, provider: &str, names: &HashMap<String, String>) -> (String, String, String) {
    let named = |head: &str| head == provider || provider.is_empty() || names.contains_key(head);
    let parts: Vec<&str> = value.split(':').filter(|part| !part.is_empty()).collect();
    if (2..=3).contains(&parts.len()) && named(parts[0]) {
        return (parts[0].to_owned(), parts[1].to_owned(), parts.get(2).map_or_else(String::new, |part| (*part).to_owned()));
    }
    if let Some((head, rest)) = value.split_once('/')
        && !rest.is_empty()
        && !head.contains(char::is_whitespace)
        && named(head)
    {
        return (head.to_owned(), rest.to_owned(), String::new());
    }
    (provider.to_owned(), value.to_owned(), String::new())
}

/// A list answer: `{ data: [ … ] }`, `{ availableModes: [ … ] }`, `{ modes: { availableModes } }`,
/// or the array itself.
fn rows(v: &Value) -> Vec<&Value> {
    v.get("data")
        .unwrap_or(v)
        .as_array()
        .or_else(|| v["availableModes"].as_array())
        .or_else(|| v["modes"]["availableModes"].as_array())
        .into_iter()
        .flatten()
        .collect()
}

/// What a config option is about: its `category`, or — from a `SessionModeState` — nothing but its
/// own id.
fn category(v: &Value) -> String {
    match &v["category"] {
        Value::String(category) => category.clone(),
        Value::Object(map) => map.get("other").and_then(Value::as_str).unwrap_or_default().to_owned(),
        _ => text(v, "id"),
    }
}

/// The catalog key of a `/api/model` row: `provider:id`, with the provider read out of an encoded
/// id when the row carries it there.
fn key_of(v: &Value, names: &HashMap<String, String>) -> String {
    let (provider, id, _) = value_parts(&text(v, "id"), &text(v, "providerID"), names);
    format!("{provider}:{id}")
}

/// `{ id, providerID, variant }` as a [`ModelRef`], its id split like a model row's; a world that
/// names the model as one string (`"provider/id"`) is read the same way.
fn model_ref(v: &Value, names: &HashMap<String, String>) -> ModelRef {
    let (value, provider, variant) = match v {
        Value::String(value) => (value.clone(), String::new(), String::new()),
        _ => (text(v, "id"), text(v, "providerID"), text(v, "variant")),
    };
    let (provider, id, split) = value_parts(&value, &provider, names);
    ModelRef { id, provider, variant: if split.is_empty() { variant } else { split } }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(v, |v, key| v.get(*key))
}

/// OpenCode's models that cost nothing (Desktop's `isFreeModel`): the untiered cost's input is 0.
/// ACP models carry `acpValue` and belong to the learner's local ACP agent, never OpenCode's
/// Console free-model tier.
fn is_free(m: &Value) -> bool {
    m["acpValue"].is_null()
        && m["providerID"] == "opencode"
        && m["cost"].as_array().and_then(|c| c.iter().find(|c| c.get("tier").is_none()).or(c.first())).is_none_or(|c| c["input"].as_f64() == Some(0.0))
}

/// Desktop's default model list (`models.tsx:128-140` `visible`): each provider's newest model in a
/// family released in the last six months, OpenCode's free models, and models with no release date.
/// A search finds the rest. `time.released` 0 is no date (`global-sync/utils.ts:122`), so a
/// configured model the server knows no date for stays listed. The keys are the parsed ones, so a
/// row whose id carries its provider is matched by what the picker shows.
fn shown(models: &[(&Value, String)], now_ms: i64) -> HashSet<String> {
    const SIX_MONTHS: f64 = 6.0 * 30.436875 * 24.0 * 3600.0 * 1000.0;
    let mut out = HashSet::new();
    let mut newest: HashMap<String, (i64, String)> = HashMap::new();
    for (m, key) in models.iter().map(|(m, key)| (*m, key)) {
        let Some(released) = m["time"]["released"].as_f64().filter(|r| *r != 0.0) else {
            out.insert(key.clone());
            continue;
        };
        let free = is_free(m);
        if free {
            out.insert(key.clone());
        }
        if (now_ms as f64 - released).abs() >= SIX_MONTHS {
            continue;
        }
        let family = format!("{}/{}/{}", m["providerID"].as_str().unwrap_or(""), m["family"].as_str().unwrap_or(""), free);
        // A tie keeps the first listed.
        if newest.get(&family).is_none_or(|(t, _)| released as i64 > *t) {
            newest.insert(family, (released as i64, key.clone()));
        }
    }
    out.extend(newest.into_values().map(|(_, key)| key));
    out
}

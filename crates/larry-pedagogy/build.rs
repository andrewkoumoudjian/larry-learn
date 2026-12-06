//! Renders the `larry-viz` skill's API section from `opencode-plugin-spec`'s `contract.json` at
//! build time (`docs/larry/VIZ.md` §1, §5), the way `apps/desktop/src/session/timeline/genui/skill.rs`
//! renders `rune-ui` from its catalog.
//!
//! The hand-written half of the skill is `prompts/viz_skill.md`; this script writes the half that
//! must not drift — the nodes and props the host actually implements — to `$OUT_DIR/viz_contract.md`,
//! which `src/lib.rs` embeds. Edit the contract, rebuild, and the skill follows.
//!
//! It never fails the build. A node that is not in the contract yet (the `viz` primitives land in
//! `opencode-plugin-spec` separately from this crate) is reported as a warning and the section says
//! so, so a worker's in-flight contract change cannot break a shared checkout; a documented prop that
//! disagrees with the contract is a warning too.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

/// The `viz` nodes the skill documents one prop table each, in the order a visual is written in.
const NODES: &[(&str, &str)] = &[
    ("slider", "A control the learner drags; its `onChange` re-renders the visual."),
    ("canvas", "A fixed-aspect vector drawing in its own coordinate box."),
    ("plot", "Axes and data: functions, points, vectors, areas and one emphasised marker."),
];

/// The layout and text nodes a visual puts around them: one line each and no prop table, because the
/// app's layout props are a hundred keys a figure never sets.
const LAYOUT: &[(&str, &str)] = &[
    ("box", "children stacked on top of each other"),
    ("row", "a horizontal stack"),
    ("col", "a vertical stack"),
    ("spacer", "flexible space in a stack"),
    ("divider", "a 1 px rule"),
    ("text", "a line of text"),
];

/// The props the skill's prose and exemplars rely on, per node: the contract is the authority, and a
/// disagreement is worth a warning in the build log rather than a silent drift in the skill.
const RELIED_ON: &[(&str, &[&str])] = &[
    ("canvas", &["viewBox", "yUp", "shapes"]),
    ("plot", &["x", "y", "grid", "xLabel", "yLabel", "ticks", "aspect", "series"]),
    ("slider", &["value", "min", "max", "step", "label", "format", "onChange"]),
];

// A build script is the boundary the clippy config's note makes room for: cargo hands it
// `CARGO_MANIFEST_DIR` and `OUT_DIR` as environment variables at run time, and there is no platform
// layer to reach them through from here.
#[allow(clippy::disallowed_methods)]
fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_owned()));
    let contract_path = manifest.join("../opencode-plugin-spec/contract.json");
    println!("cargo:rerun-if-changed={}", contract_path.display());

    let rendered = match fs::read_to_string(&contract_path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(contract) => render(&contract),
            Err(error) => {
                println!("cargo:warning=larry-viz skill: {} is not valid JSON: {error}", contract_path.display());
                missing(&format!("The contract at `{}` could not be read.", contract_path.display()))
            }
        },
        Err(error) => {
            println!(
                "cargo:warning=larry-viz skill: cannot read {}: {error}",
                contract_path.display()
            );
            missing("The plugin contract is not available to this build.")
        }
    };

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_owned())).join("viz_contract.md");
    if let Err(error) = fs::write(&out, &rendered) {
        println!("cargo:warning=larry-viz skill: cannot write {}: {error}", out.display());
    }
}

/// The generated section: the contract's version, then each node with the props the host decodes.
///
/// `push_str(&format!(..))` rather than `writeln!`: writing a `String` cannot fail, and the lints here
/// deny leaving a `fmt::Result` on the floor.
fn render(contract: &Value) -> String {
    let version = contract.get("contract").and_then(Value::as_str).unwrap_or("unknown");
    let records = records(contract);
    let nodes: BTreeMap<&str, &Value> = contract
        .get("nodes")
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|node| Some((node.get("name")?.as_str()?, node)))
                .collect()
        })
        .unwrap_or_default();

    let mut out = String::with_capacity(3_072);
    out.push_str(&format!(
        "## The host's contract\n\nGenerated from `crates/opencode-plugin-spec/contract.json` (contract {version}) when this text was \
         built, so the nodes and props below are the ones the host decodes. `**Required.**` marks a prop the node needs; every \
         other prop may be left out, and each node also takes the app's layout props (`pad`, `gap`, `w`, `h`, `grow`, …) \
         that a figure rarely needs.\n\n"
    ));

    let absent: Vec<&str> = NODES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !nodes.contains_key(name))
        .collect();

    for (name, about) in NODES {
        out.push_str(&format!("### `{name}`\n\n{about}\n\n"));
        let Some(node) = nodes.get(name) else {
            out.push_str(&format!(
                "_Not in this build's contract yet: the host here may not draw `{name}`. Check the visual with \
                 `learn_viz_check` before sending it._\n\n"
            ));
            continue;
        };
        if let Some(doc) = node.get("doc").and_then(Value::as_str) {
            out.push_str(&format!("{}.\n\n", doc.trim().trim_end_matches('.')));
        }
        match node.get("props").and_then(Value::as_str) {
            Some(props) => {
                let mut rows = Vec::new();
                collect(&records, props, &mut rows);
                if rows.is_empty() {
                    out.push_str("_No props._\n\n");
                } else {
                    out.push_str("| prop | type | |\n| --- | --- | --- |\n");
                    for (prop, ty, required, doc) in rows {
                        let flag = if required { "**Required.** " } else { "" };
                        let ty = ty.replace('|', "\\|");
                        let doc = doc.replace('|', "\\|");
                        out.push_str(&format!("| `{prop}` | `{ty}` | {flag}{doc} |\n"));
                    }
                    out.push('\n');
                }
            }
            None => out.push_str("_Takes no props._\n\n"),
        }
    }

    let layout: Vec<String> = LAYOUT
        .iter()
        .map(|(name, about)| {
            let note = if nodes.contains_key(name) { "" } else { ", not in this contract" };
            format!("`{name}` ({about}{note})")
        })
        .collect();
    out.push_str(&format!(
        "### Layout\n\n{}: the same layout nodes the app's plugins use, each taking the app's own layout props.\n\n",
        layout.join(", ")
    ));

    for (node, props) in RELIED_ON {
        let Some(entry) = nodes.get(node) else {
            continue;
        };
        let Some(record) = entry.get("props").and_then(Value::as_str) else {
            continue;
        };
        let mut rows = Vec::new();
        collect(&records, record, &mut rows);
        let known: Vec<&str> = rows.iter().map(|(prop, ..)| *prop).collect();
        let unknown: Vec<&str> = props.iter().copied().filter(|prop| !known.contains(prop)).collect();
        if !unknown.is_empty() {
            println!(
                "cargo:warning=larry-viz skill: `{node}` in contract {version} has no {}: fix prompts/viz_skill.md and the fixtures",
                unknown.iter().map(|prop| format!("`{prop}`")).collect::<Vec<_>>().join(", ")
            );
        }
    }

    if !absent.is_empty() {
        println!(
            "cargo:warning=larry-viz skill: contract has no {} yet: the skill says so instead of documenting them",
            absent.join(", ")
        );
    }

    out.push_str(
        "### The palette\n\nA colour is a tone word, never a value: `ink` (the main line), `weak` (secondary, `UI_SMALL` labels \
         and ticks), `accent` (the one thing that changes), `success`, `warning`, `danger` (only when something failed) and \
         `grid` (axes and gridlines). `hex()` is rejected by the host.\n",
    );
    out
}

/// The contract's record types, by name.
fn records(contract: &Value) -> BTreeMap<&str, &Value> {
    contract
        .get("types")
        .and_then(Value::as_array)
        .map(|types| {
            types
                .iter()
                .filter_map(|ty| Some((ty.get("name")?.as_str()?, ty)))
                .collect()
        })
        .unwrap_or_default()
}

/// One record's own fields: `(name, type, required, doc)`.
///
/// The base record is skipped on purpose. `UiCanvasProps`, `UiPlotProps` and `UiSliderProps` all extend
/// the app's `UiLayoutProps` — a hundred keys (`cursor`, `dir`, `pin`, …) a figure never sets — and
/// listing them buries the props that matter. The section's intro says the layout props are there.
fn collect<'a>(
    records: &BTreeMap<&str, &'a Value>,
    name: &str,
    out: &mut Vec<(&'a str, String, bool, String)>,
) {
    let Some(record) = records.get(name) else {
        return;
    };
    for field in record.get("fields").and_then(Value::as_array).into_iter().flatten() {
        let Some(field_name) = field.get("name").and_then(Value::as_str) else {
            continue;
        };
        let ty = field.get("type").and_then(Value::as_str).unwrap_or("any");
        let required = !ty.trim().ends_with('?');
        let doc = field.get("doc").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        out.push((field_name, ty.trim().trim_end_matches('?').to_owned(), required, doc));
    }
}

/// The section when the contract cannot be read at all: still a valid document, and it says why.
fn missing(why: &str) -> String {
    let names: Vec<String> = NODES.iter().map(|(name, _)| format!("`{name}`")).collect();
    format!(
        "## The host's contract\n\n{why} The visual nodes ({}) are in `crates/opencode-plugin-spec/contract.json`; read them \
         there before writing a visual, and check it with `learn_viz_check`.\n\nColours are tone words: `ink`, `weak`, \
         `accent`, `success`, `warning`, `danger`, `grid`. Never `hex()`.\n",
        names.join(", ")
    )
}

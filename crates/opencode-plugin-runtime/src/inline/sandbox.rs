//! What an inline script may do: one `rune-psychoscript` VM with `@rune/ui` and `view`, this host's
//! own contract nodes, the runtime's per-entry watchdog, a memory cap, and a counting shim so the
//! §4 budget is measured as the script draws.
//!
//! There is no second VM host here: this is the same [`ScriptOptions`] seam every plugin half runs
//! on. What it leaves out is the plugin host — no services, no registered host modules, no
//! `require` of anything but the script's own file, and no clock beyond `view.now()`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rune::TextStyle;
use rune_psychoscript::{ENTRY, Host, JsResult, ScriptOptions, Sources, Val};

use super::budget::{BUDGET, Counts};
use crate::{theme, ui_nodes};

/// The reply's module name: its lines are the fence body's lines.
pub(crate) const BODY: &str = "inline.js";

/// The entry the runtime writes over the reply's body: it counts the nodes the script builds, then
/// hands over the script's own `render`.
const SHIM: &str = include_str!("shim.js");

/// The per-entry watchdog the runtime already gives every plugin surface: 250 ms
/// (`ScriptOptions::time_limit`'s default, `docs/larry/VIZ.md` §3).
const WATCHDOG: Duration = Duration::from_millis(250);

/// The reachable heap one inline script may hold: a figure's worth, not a plugin's.
const MEMORY: usize = 16 << 20;

/// The script's source as its files: the runtime's shim as the entry, the reply's body beside it.
pub(crate) fn sources(body: &str) -> Sources {
    Sources::new().with(ENTRY, SHIM).with(BODY, body)
}

/// The options an inline script's VM runs with, for a host whose window state is `S` (the harness the
/// contract nodes attach their handlers to; a headless render passes `()`).
pub(crate) fn options<S: 'static>(counts: Rc<Cell<Counts>>) -> ScriptOptions {
    let nodes = ui_nodes::base_nodes::<S>(|_| None, |_| None);
    let mut options = ScriptOptions::new()
        .with_ui(true)
        // A prop the contract doesn't know is its author's typo, and a typo is an error to fix.
        .strict_props(true)
        .palette(Rc::new(theme::palette))
        .text(TextStyle::new(13.0, 440.0), [440.0, 530.0, 600.0, 700.0])
        .time_limit(WATCHDOG)
        .memory_limit(MEMORY);
    for node in nodes {
        options = options.node(node);
    }
    options.setup(move |host| {
        counting(host, counts.clone())?;
        // `ui.now()` and the `fn`-series sampler every figure node expects (contract 1.20).
        crate::viz::install(host)
    })
}

/// Installs `__inlineCount` and `__inlineReset`, the two globals the shim calls: the budget is
/// measured by the **host nodes** the script builds, so a script that goes over stops at the node
/// that did it and says which limit it broke.
///
/// A `canvas`'s shapes are data inside one node, not nodes of their own, so they never count here —
/// a figure's cap is its own (`docs/larry/VIZ.md` §4).
fn counting(host: &mut Host<'_>, counts: Rc<Cell<Counts>>) -> JsResult<()> {
    let reset_counts = counts.clone();
    let ctx = host.ctx();
    let count = ctx.new_local_fn("__inlineCount", move |ctx, args| {
        let Some(kind) = ctx.as_str(args.get(0)) else {
            return Err(ctx.type_error("__inlineCount needs a node name"));
        };
        // `ui.now()` is the frame clock, not an element; `ui.hex()` is a colour the contract
        // refuses. Everything else is a node, so it counts.
        if kind == "now" {
            return Ok(Val::UNDEFINED);
        }
        if kind == "hex" {
            return Err(ctx.error("an inline script draws in tone words (ink, weak, accent, success, warning, danger, grid), not hex()"));
        }
        let mut next = counts.get();
        next.add(&kind);
        counts.set(next);
        match BUDGET.over(next) {
            Some(line) => Err(ctx.error(&format!("over budget: {line}"))),
            None => Ok(Val::UNDEFINED),
        }
    });
    let reset = ctx.new_local_fn("__inlineReset", move |_, _| {
        reset_counts.set(Counts::default());
        Ok(Val::UNDEFINED)
    });
    host.global("__inlineCount", count);
    host.global("__inlineReset", reset);
    Ok(())
}

/// Whether `source` requires anything but `@rune/ui`: an inline script may not reach another module,
/// a service, the network or a file, so such a `require` is an error before the VM sees it.
pub(crate) fn stray_require(source: &str) -> Option<String> {
    const ALLOWED: [&str; 1] = ["@rune/ui"];
    let mut rest = source;
    while let Some(at) = rest.find("require") {
        rest = &rest[at + "require".len()..];
        let Some(after) = rest.trim_start().strip_prefix('(') else { continue };
        let trimmed = after.trim_start();
        let Some(quote) = trimmed.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let spec = &trimmed[1..];
        let Some(end) = spec.find(quote) else { continue };
        let spec = &spec[..end];
        if !ALLOWED.contains(&spec) {
            return Some(format!("an inline script may only require(\"@rune/ui\"), not require(\"{spec}\")"));
        }
    }
    None
}

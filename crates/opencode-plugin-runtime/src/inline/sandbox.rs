//! What an inline script may do: one `rune-psychoscript` VM with `@rune/ui` and `view`, this host's
//! own contract nodes, the runtime's per-entry watchdog, a memory cap, and a counting shim so the
//! §4 budget is measured as the script draws.
//!
//! There is no second VM host here: this is the same [`ScriptOptions`] seam every plugin half runs
//! on. What it leaves out is the plugin host — no services, no registered host modules, no
//! `require` of anything but `@rune/ui`, and no clock beyond `ui.now()`.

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

/// The property `@rune/ui` carries the budget hooks on for the entry's first lines. The entry takes
/// them off the module and deletes the property before the reply's module loads, so the hooks are
/// names in the entry's own scope, never `globalThis`'s (`docs/larry/VIZ.md` §4).
const HOOKS: &str = "__budget";

/// The per-entry watchdog the runtime already gives every plugin surface: 250 ms
/// (`ScriptOptions::time_limit`'s default, `docs/larry/VIZ.md` §3).
const WATCHDOG: Duration = Duration::from_millis(250);

/// The reachable heap one inline script may hold: a figure's worth, not a plugin's.
const MEMORY: usize = 16 << 20;

/// The entry's first lines: the budget hooks, taken off `@rune/ui` — and deleted there, so the
/// reply's module cannot reach them — into the entry module's own scope. `__hooks` stands for
/// [`HOOKS`].
const PRELUDE: &str = "\
const hooks = (function (ui) { var b = ui.__hooks; delete ui.__hooks; return b; })(require(\"@rune/ui\"));
if (!hooks || typeof hooks.count !== \"function\" || typeof hooks.reset !== \"function\") {
  throw new Error(\"an inline script has no budget hooks\");
}
const __inlineCount = hooks.count, __inlineReset = hooks.reset;
";

/// The entry as the VM evaluates it: the budget hooks, moved out of `@rune/ui`, then the shim, whose
/// `__inlineCount` and `__inlineReset` resolve to them.
///
/// A reply that calls `__inlineReset()` by name finds nothing: an inline script may draw a figure,
/// but it cannot clear the budget it is counted against. The shim's lines sit four lines lower than
/// the file they came from, which only the shim's own error (it throws one) reads.
fn entry() -> String {
    format!("{}{SHIM}", PRELUDE.replace("__hooks", HOOKS))
}

/// The script's source as its files: the runtime's shim as the entry, the reply's body beside it.
pub(crate) fn sources(body: &str) -> Sources {
    Sources::new().with(ENTRY, entry()).with(BODY, body)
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
        only_ui(host)?;
        counting(host, counts.clone())?;
        // `ui.now()` and the `fn`-series sampler every figure node expects (contract 1.20).
        crate::viz::install(host)
    })
}

/// `@rune/ui` and nothing else, at runtime as well as in [`stray_require`]'s pre-scan (which cannot
/// see a specifier a template literal or a computed string builds, and which reads a mention in a
/// comment as a call). Every specifier the VM has no module for already fails in its own `require`
/// — `require("fs")`, a path that escapes the script's folder, a name built at runtime — so the one
/// module left to refuse is the VM's other built-in, which a reply could otherwise require for its
/// timers and signals.
fn only_ui(host: &mut Host<'_>) -> JsResult<()> {
    let ctx = host.ctx();
    let refuse = ctx.new_local_fn("new", |ctx, _| {
        Err(ctx.error("an inline script may only require(\"@rune/ui\")"))
    });
    let signal = ctx.new_object(1);
    ctx.obj_set_str(signal, "new", refuse);
    host.register_module("@rune/signal", signal);
    Ok(())
}

/// Installs the budget hooks on `@rune/ui`, where only the runtime's entry can take them: the budget
/// is measured by the **host nodes** the script builds, so a script that goes over stops at the node
/// that did it and says which limit it broke.
///
/// They are not globals: [`entry`] moves them into the entry module's own scope and deletes their
/// property before the reply's module loads, so a reply cannot call `__inlineReset()` to clear the
/// counters it is measured by, and the counters themselves stay in this closure.
///
/// A `canvas`'s shapes are data inside one node, not nodes of their own, so they never count here —
/// a figure's cap is its own (`docs/larry/VIZ.md` §4).
fn counting(host: &mut Host<'_>, counts: Rc<Cell<Counts>>) -> JsResult<()> {
    let Some(ui) = host.get_module("@rune/ui") else { return Ok(()) };
    let reset_counts = counts.clone();
    let ctx = host.ctx();
    let count = ctx.new_local_fn("count", move |ctx, args| {
        let Some(kind) = ctx.as_str(args.get(0)) else {
            return Err(ctx.type_error("the budget counter needs a node name"));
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
    let reset = ctx.new_local_fn("reset", move |_, _| {
        reset_counts.set(Counts::default());
        Ok(Val::UNDEFINED)
    });
    let hooks = ctx.new_object(2);
    ctx.obj_set_str(hooks, "count", count);
    ctx.obj_set_str(hooks, "reset", reset);
    ctx.obj_set_str(ui, HOOKS, hooks);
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

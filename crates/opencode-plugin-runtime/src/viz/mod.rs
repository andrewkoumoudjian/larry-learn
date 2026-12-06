//! The contract's figure primitives (contract 1.20): `ui.canvas`, `ui.plot` and `ui.slider`.
//!
//! A figure is drawn with Rune's vector [`Shape`](rune::Shape) on a `canvas_with` element, so it
//! repaints from its laid-out size and stays crisp at every scale, and its words — tick values,
//! axis names, a marker's label, a canvas `label` — are `text` elements on the app's own
//! [text tokens](opencode_ui::style::UI_SMALL). Nothing here draws text into a shape, so the
//! figure inherits the theme's type, its palette and its accessibility.
//!
//! Colors are **tone words only** ([`TONE`]), resolved from `Pal` per render; a figure never takes
//! a literal color, so printing one follows the theme and the app's monochrome-plus-one-accent
//! design (`docs/larry/DESIGN.md`).
//!
//! # Where a figure's geometry comes from
//!
//! Shapes are built in the element's own **points**, from the `[width, height]` the paint-time
//! builder is given, so a 1.25 px stroke is 1.25 px wide at every size and dashes and arrow heads
//! keep their length. Words are placed by **fractions of the box they hang in** (`w_frac` /
//! `h_frac` stops) and by point offsets, so a figure's labels sit on its ticks at every width
//! without the host ever measuring anything.
//!
//! # `fn` series
//!
//! A JS callback cannot be called from a host node — the render has finished by the time a node
//! is built — so the runtime samples `fn` series **in the plugin VM**, where the call still runs
//! inside Rune's per-call watchdog, and hands the node plain points: see `viz/sampler.js`, which
//! [`install`] puts around `ui.plot`.

#![forbid(unsafe_code)]

mod canvas;
mod plot;
mod sketch;
mod slider;
mod svg;

use std::cell::Cell;

use opencode_ui::palette::{Pal, pal};
use rune::{El, TextStyle, col, el, row, text};
use rune_psychoscript::bridge::Val;
use rune_psychoscript::{Data, Host, JsResult, NodeArgs};

pub use canvas::canvas;
pub use plot::plot;
pub use slider::slider;

/// The tone words a figure's `stroke` and `fill` take, in the contract's order.
pub const TONE: [&str; 7] = ["ink", "weak", "accent", "success", "warning", "danger", "grid"];

thread_local! {
    /// The frame clock in seconds, set by the host each frame ([`tick`]) and read by
    /// `ui.now()`.
    static NOW: Cell<f64> = const { Cell::new(0.0) };
}

/// Sets the frame clock `ui.now()` returns, in seconds. A host calls this once a frame, on the
/// same clock it polls scripts with, so a visual's animation follows the app's frames and a
/// headless render stays deterministic.
pub fn tick(seconds: f64) {
    NOW.set(if seconds.is_finite() { seconds } else { 0.0 });
}

/// The frame clock in seconds, as of the last [`tick`].
pub fn now() -> f64 {
    NOW.get()
}

/// Adds what the figure nodes need beyond the host nodes themselves: `ui.now()`, the frame clock
/// in seconds, and the sampler that turns `ui.plot`'s `fn` series into points, at most 512
/// samples, inside the plugin VM and so inside its watchdog. Call it from a script's setup, after
/// the UI module exists.
pub fn install(host: &mut Host<'_>) -> JsResult<()> {
    let Some(ui) = host.get_module("@rune/ui") else {
        return Ok(());
    };
    let ctx = host.ctx();
    let clock = ctx.new_local_fn("now", |_ctx, _args| Ok(Val::from(now())));
    ctx.obj_set_str(ui, "now", clock);
    let sampler = crate::chunk::eval(ctx, "=opencode.viz", SAMPLER)?;
    crate::js::call_fn_val(ctx, sampler, Val::UNDEFINED, &[ui])?;
    Ok(())
}

/// `viz/sampler.js`: the `ui.plot` wrapper that samples `fn` series in the plugin VM.
const SAMPLER: &str = include_str!("sampler.js");

/// A node's palette, by its dark flag.
pub(crate) fn palette(a: &NodeArgs) -> Pal {
    *pal(a.dark())
}

/// The color tone word `word` names, or `None` for a word outside [`TONE`].
pub(crate) fn tone(pal: &Pal, word: &str) -> Option<rune::Color> {
    Some(match word {
        "ink" => pal.text,
        "weak" => pal.muted,
        "accent" => pal.accent,
        "success" => pal.success,
        "warning" => pal.warning,
        "danger" => pal.danger,
        "grid" => pal.border_muted,
        _ => return None,
    })
}

/// A data value as a finite number pair, such as a shape's `[x, y]`.
pub(crate) fn pair(data: &Data) -> Option<[f32; 2]> {
    let Data::List(items) = data else { return None };
    let mut out = [0.0f32; 2];
    for (slot, item) in out.iter_mut().zip(items.iter()) {
        *slot = num(item)? as f32;
    }
    (items.len() >= 2 && out.iter().all(|v| v.is_finite())).then_some(out)
}

/// A data value as a finite number list, such as a `viewBox`'s `[x0, y0, x1, y1]`.
pub(crate) fn quad(data: &Data) -> Option<[f32; 4]> {
    let Data::List(items) = data else { return None };
    let mut out = [0.0f32; 4];
    for (slot, item) in out.iter_mut().zip(items.iter()) {
        *slot = num(item)? as f32;
    }
    (items.len() >= 4 && out.iter().all(|v| v.is_finite())).then_some(out)
}

/// A data value as points, dropping anything that is not a finite `[x, y]`.
pub(crate) fn points(data: &Data) -> Vec<[f32; 2]> {
    let Data::List(items) = data else { return Vec::new() };
    items.iter().filter_map(pair).collect()
}

/// A data value as a finite number.
pub(crate) fn num(data: &Data) -> Option<f64> {
    match data {
        Data::Number(n) if n.is_finite() => Some(*n),
        Data::Integer(n) => Some(*n as f64),
        _ => None,
    }
}

/// A `dash: [dash, gap]` prop in points, or a solid stroke.
pub(crate) fn dash(data: &Data) -> Option<[f32; 2]> {
    let dash = pair(data)?;
    (dash[0] > 0.0 && dash[1] >= 0.0).then_some([dash[0], dash[1].max(0.5)])
}

/// A range prop: `[min, max]`, or `None` for `"auto"` and a missing value.
pub(crate) fn range(a: &NodeArgs, key: &str) -> Option<[f32; 2]> {
    let found = pair(&a.data(key).unwrap_or(Data::Nil))?;
    (found[1] > found[0]).then_some(found)
}

/// How many decimals a tick step or a control's step needs to land on a value exactly: one for a
/// half, two for a quarter, none for a ten. Stops at four.
pub(crate) fn decimals(step: f64) -> usize {
    if !step.is_finite() || step <= 0.0 {
        return 0;
    }
    let mut places = 0;
    let mut scaled = step;
    while places < 4 && (scaled - scaled.round()).abs() > 1e-6 {
        scaled *= 10.0;
        places += 1;
    }
    places
}

/// Where a word sits on a point of the box it is placed in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Across {
    Start,
    Middle,
    End,
}

/// Where a word sits above or below a point of the box it is placed in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Down {
    Top,
    Middle,
    Bottom,
}

/// A word at a fraction of the box a figure draws in, nudged by whole points.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub across: Across,
    pub down: Down,
}

impl Place {
    /// A word centred on the point at `[x, y]`, as a tick value and a marker's label sit.
    pub fn at(x: f32, y: f32) -> Place {
        Place { x, y, dx: 0.0, dy: 0.0, across: Across::Middle, down: Down::Middle }
    }

    /// The same place, nudged `dx` and `dy` points.
    pub fn nudge(mut self, dx: f32, dy: f32) -> Place {
        self.dx = dx;
        self.dy = dy;
        self
    }

    /// The same place, aligned across and down its point.
    pub fn align(mut self, across: Across, down: Down) -> Place {
        self.across = across;
        self.down = down;
        self
    }
}

/// A word at [`Place`], in `font` and `ink`.
///
/// The stops are fractions of the box this is a child of (`w_frac` / `h_frac`), so it lands on
/// the same place at every width; the word itself hangs off a zero-sized box, which centres it,
/// starts it or ends it exactly on the stop, as `anchor` and `align` ask.
pub(crate) fn label(key: String, place: Place, words: String, font: TextStyle, ink: rune::Color) -> El {
    let mut across = row().w(0.0).h(0.0);
    across = match place.across {
        Across::Start => across.justify_start(),
        Across::Middle => across.justify_center(),
        Across::End => across.justify_end(),
    };
    across = match place.down {
        Down::Top => across.items_start(),
        Down::Middle => across.items_center(),
        Down::Bottom => across.items_end(),
    };
    row()
        .key(key)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(el().w_frac(place.x.clamp(0.0, 1.0)))
        .child(
            col()
                .w(0.0)
                .h_full()
                .items_start()
                .justify_start()
                .child(el().h_frac(place.y.clamp(0.0, 1.0)))
                .child(across.ml(place.dx).mt(place.dy).child(text(words).font(font).color(ink))),
        )
}

/// A figure's own text style: the app's small token, with tabular figures so values line up.
pub(crate) fn figure_text() -> TextStyle {
    opencode_ui::style::UI_SMALL.features("\"tnum\"")
}

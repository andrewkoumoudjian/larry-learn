//! A reply's ```` ```viz ```` fences: one small script the app runs, drawn in the reply
//! (`docs/larry/VIZ.md` §3).
//!
//! A fence's source is one module; the app's [`VizHost`] compiles and runs it, and session-view owns
//! what a fence *is*: where it draws, what chrome it sits in, when it polls, and what a reader sees
//! when it can't run. The state machine is [`machine`]'s; nothing here depends on the app or on the
//! runtime that hosts the script.
//!
//! Chrome is a diagram's: the same quiet surface and radius at the reply's column
//! (`style::DIAGRAM_*`) and a hover-revealed "View source" toggle. When it fails, one weak line and
//! the error show at once and the source stays behind that toggle — never a red box, and never a
//! code dump on a learner.

pub mod machine;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use rune::{El, Live, Tx, col, el, text};

use machine::{VizEffect, VizEvent, VizState, step};

use crate::TimelineHost;
use crate::disclosure;
use crate::palette::Pal;
use crate::style;

/// An error a visual's source has, at the fence body's line (1-based, 0 with no location).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VizError {
    /// The fence body's line, 1-based.
    pub line: usize,
    /// What went wrong.
    pub message: String,
}

impl fmt::Display for VizError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            0 => f.write_str(&self.message),
            line => write!(f, "line {line}: {}", self.message),
        }
    }
}

/// One compiled visual, as the app runs it.
///
/// A host implements this over its script runtime (Larry Learn's is
/// `opencode_plugin_runtime::inline`); session-view only ever calls it.
pub trait VizScript {
    /// Its nodes for `dark`, `now` seconds into the frame clock.
    fn render(&self, dark: bool, now: f64) -> El;
    /// Runs the work that frame is due; true when the script did something.
    fn poll(&self, now: f64, tx: &mut Tx) -> bool;
    /// Why it can't draw any more, once that is known.
    fn error(&self) -> Option<Vec<VizError>>;
}

/// What the timeline's ```` ```viz ```` fences need from the app.
pub trait VizHost {
    /// Compiles a fence's source into one live script, or the line-numbered errors it has.
    fn compile(&self, source: &str) -> Result<Box<dyn VizScript>, Vec<VizError>>;
    /// The source saved as `<subject>/artifacts/viz/<name>.js`, for a ```` ```viz <name> ```` fence
    /// with an empty body.
    fn saved(&self, name: &str) -> Option<String>;
    /// The scripts the timeline's fences hold: a script outlives the frame that drew it.
    fn vizzes(&self) -> &Vizzes;
    /// Whether a fence's source starts open. A learner gets it shut; a demo scene, or a build that
    /// shows a script off, answers `true` and every card starts as the code it arrived as.
    fn source_open(&self) -> bool {
        false
    }
}

/// One ```` ```viz ```` fence found in a reply.
pub struct Fence {
    /// Its opening fence's line inside the reply (1-based), which names it.
    pub line: usize,
    /// The whole fence's byte range in the reply, its fences included.
    pub at: Range<usize>,
    /// The saved name of a fence with an empty body: ```` ```viz eigen-2x2 ````.
    pub name: Option<String>,
    /// The body's byte range in the reply, which is what compiles.
    pub code: Range<usize>,
    /// Its closing fence hasn't arrived yet.
    pub open: bool,
}

/// Every ```` ```viz ```` fence in `body`, in order.
///
/// A fence is a line of three or more backticks or tildes whose info string starts with `viz`,
/// ended by a line of the same marker at least as long and nothing else but spaces — the shape
/// rune-kit's own parser gives a code fence, so what is a visual here is a code block there.
pub fn fences(body: &str) -> Vec<Fence> {
    let mut out = Vec::new();
    let mut open: Option<(u8, usize, usize, usize, Option<String>, usize)> = None;
    let mut at = 0usize;
    for (line_no, line) in (1usize..).zip(body.split_inclusive('\n')) {
        let start = at;
        at += line.len();
        let text = line.trim_end_matches('\n');
        let trimmed = text.trim_start_matches(' ');
        let marker = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let run = marker.map_or(0, |m| trimmed.chars().take_while(|c| *c == m).count());
        match open.clone() {
            Some((kind, len, fence_at, body_at, name, fence_line)) => {
                let closes = marker.is_some_and(|m| m as u8 == kind) && run >= len && trimmed[run..].trim().is_empty();
                if closes {
                    out.push(Fence { line: fence_line, at: fence_at..at, name: name.clone(), code: body_at..start, open: false });
                    open = None;
                }
            }
            None => {
                if let Some(m) = marker
                    && run >= 3
                    && !(m == '`' && trimmed[run..].contains('`'))
                {
                    let info = trimmed[run..].trim();
                    let mut words = info.split_whitespace();
                    if words.next() == Some("viz") {
                        let name = words.next().map(str::to_owned);
                        open = Some((m as u8, run, start, at, name, line_no));
                    }
                }
            }
        }
    }
    if let Some((_, _, fence_at, body_at, name, fence_line)) = open {
        out.push(Fence { line: fence_line, at: fence_at..body.len(), name, code: body_at..body.len(), open: true });
    }
    out
}

/// One fence drawn: the app's visual, compiled and run on its first frame, or the card that says it
/// didn't run (`docs/larry/VIZ.md` §3).
///
/// A ```` ```viz <name> ```` fence with an empty body draws the source saved under `name`, through
/// [`VizHost::saved`]. While the fence still streams its body, the caller keeps it as the code block
/// it is and never calls this.
pub fn fence<S: TimelineHost>(s: &S, p: &Pal, scope: &str, line: usize, body: &str, name: Option<&str>, streaming: bool) -> El {
    let Some(host) = s.viz() else { return el() };
    if streaming {
        return el();
    }
    let saved = body.trim().is_empty().then(|| name.and_then(|n| host.saved(n))).flatten();
    let key = key_of(scope, line, saved.as_deref().unwrap_or(body));
    match (&saved, name) {
        (None, Some(name)) if body.trim().is_empty() => return missing::<S>(s, p, scope, key, format!("no saved visual named {name}")),
        _ => {}
    }
    let source = saved.as_deref().unwrap_or(body);
    host.vizzes().frame(s, p, scope, key, source).unwrap_or_else(el)
}

/// A fence whose source couldn't be found: the failure card, with the reason in the source view's
/// place.
fn missing<S: TimelineHost>(s: &S, p: &Pal, scope: &str, key: u64, message: String) -> El {
    let state = VizState::Failed { errors: vec![VizError { line: 0, message }] };
    part::<S>(s, p, scope, key, "", &state, Live::new([0.0; 4]), false)
}

/// The visuals the timeline's fences hold, by fence.
#[derive(Default)]
pub struct Vizzes {
    slots: RefCell<HashMap<u64, Slot>>,
    /// Bumped by [`Vizzes::poll`], so a slot nothing has drawn for a while can go.
    frame: Cell<u64>,
}

struct Slot {
    state: VizState,
    /// Where it drew last frame (window points), for knowing whether it is on screen.
    rect: Live<[f32; 4]>,
    /// The last frame that drew it.
    seen: Cell<u64>,
}

/// The visuals one timeline keeps live at once. Past this the ones nothing has drawn for a while go,
/// so a long transcript never keeps every script its fences ever compiled.
const SLOTS_MAX: usize = 24;

/// How many frames a fence may go undrawn before a full timeline drops its script.
const SLOTS_KEEP: u64 = 240;

/// The key of one fence: its reply, its line in it, and what it says.
pub fn key_of(scope: &str, line: usize, source: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    (scope, line, source).hash(&mut h);
    h.finish()
}

impl Vizzes {
    /// This fence's visual, compiled on its first frame: `scope` names the reply's part, `key` the
    /// fence, `source` its body (already resolved from a saved name).
    ///
    /// `None` leaves the fence as the code block it arrived as: while it still streams, or when the
    /// app has no script host at all.
    #[allow(clippy::too_many_arguments)]
    pub fn frame<S: TimelineHost>(&self, s: &S, p: &Pal, scope: &str, key: u64, source: &str) -> Option<El> {
        let host = s.viz()?;
        let source_open = host.source_open();
        let mut slots = self.slots.borrow_mut();
        let slot = match slots.entry(key) {
            Entry::Occupied(slot) => slot.into_mut(),
            Entry::Vacant(slot) => {
                let mut state = VizState::Compiling;
                step(&mut state, VizEvent::Compiled(host.compile(source)));
                slot.insert(Slot { state, rect: Live::new([0.0; 4]), seen: Cell::new(self.frame.get()) })
            }
        };
        slot.seen.set(self.frame.get());
        step(&mut slot.state, VizEvent::Motion(!s.reduced_motion()));
        // The source stays shut until the reader asks for it: a learner gets the reason, and whoever
        // needs the script is one hover away.
        let open = disclosure::is_open(s, &source_key(key), source_open);
        let rect = slot.rect.clone();
        Some(part::<S>(s, p, scope, key, source, &slot.state, rect, open))
    }

    /// Runs every live fence's script for this frame, and asks for the redraw its work needs.
    ///
    /// A visual is *seen* by being drawn ([`Vizzes::frame`]), never by being polled: a fence that
    /// scrolled away is still polled as a paused script, and if that stamped it too, nothing old
    /// would ever be evicted and every script its fences ever compiled would stay live.
    pub fn poll<S: TimelineHost>(&self, s: &S, now: f64, tx: &mut Tx) -> bool {
        if s.viz().is_none() {
            return false;
        }
        let frame = self.frame.get() + 1;
        self.frame.set(frame);
        let viewport = viewport::<S>(s);
        let still = s.reduced_motion();
        let mut slots = self.slots.borrow_mut();
        let mut redraw = false;
        for slot in slots.values_mut() {
            let animating = visible(slot.rect.get(), viewport) && !still;
            if step(&mut slot.state, VizEvent::Motion(animating)) == VizEffect::Poll
                && let VizState::Live { script, .. } = &mut slot.state
            {
                let ran = script.poll(now, tx);
                if ran {
                    tx.live_only();
                    redraw = true;
                }
                step(&mut slot.state, VizEvent::Ticked { now, ran });
            }
            // A paused visual still draws its last frame, so an error it hit while rendering is
            // news even when nothing polls it (offscreen, or under reduced motion): the card says
            // so instead of a frame that silently stopped changing.
            if let Some(errors) = slot.state.script().and_then(|script| script.error()) {
                step(&mut slot.state, VizEvent::Broke(errors));
                redraw = true;
            }
        }
        if slots.len() > SLOTS_MAX {
            let oldest = frame.saturating_sub(SLOTS_KEEP);
            slots.retain(|_, slot| slot.seen.get() > oldest);
        }
        redraw
    }
}

/// Whether `rect` overlaps the timeline's scroll viewport; a fence nothing has measured yet counts as
/// off screen until it draws, so a visual never animates where it can't be seen.
fn visible(rect: [f32; 4], viewport: Option<[f32; 4]>) -> bool {
    let Some([_, top, _, h]) = viewport else { return false };
    let [_, y, _, height] = rect;
    height > 0.0 && h > 0.0 && y + height > top && y < top + h
}

/// The timeline's scroll viewport, as it last laid out.
fn viewport<S: TimelineHost>(s: &S) -> Option<[f32; 4]> {
    let id = s.active_session_id()?;
    rune::memo::layout_with(&format!("scroll-{id}"), |r| r)
}

/// The disclosure key of a fence's source view.
fn source_key(key: u64) -> String {
    format!("viz-source-{key}")
}

/// A fence's visual: the diagram card's own surface and radius, the script's nodes inside it, and the
/// source under them when the reader asks for it.
#[allow(clippy::too_many_arguments)]
fn part<S: TimelineHost>(s: &S, p: &Pal, scope: &str, key: u64, source: &str, state: &VizState, rect: Live<[f32; 4]>, source_open: bool) -> El {
    let width = crate::genui::width(s);
    let body = match state {
        VizState::Compiling => el(),
        VizState::Live { script, now } | VizState::Paused { script, now } => script.render(p.dark, *now),
        VizState::Failed { .. } => failed(p),
    };
    let mut card = col()
        .key(format!("viz-{scope}-{key}"))
        .drawn_rect_into(&rect)
        .w_full()
        .max_w(width)
        .radius(style::DIAGRAM_RADIUS)
        // No clip: a figure's axis labels sit at its edges, and its card cuts nothing it draws.
        .fill(p.bg_base)
        .border(0.5, p.border_muted)
        .padding(style::DIAGRAM_PAD)
        .gap(12.0)
        .child(body)
        // Pinned like a diagram's expand button: quiet over the card's top right, in the flow of
        // nothing, so it never moves what the script drew.
        .child(toggle::<S>(p, key).pin(None, Some(6.0), Some(6.0), None));
    // The reason always shows, one weak line under the body; the code that caused it only when the
    // reader opens the source.
    for error in state.errors().unwrap_or_default() {
        card = card.child(text(error.to_string()).font(style::UI_SMALL).color(p.faint).w_full());
    }
    if source_open {
        card = card.child(source_view::<S>(p, key, source, width));
    }
    card
}

/// "This visual didn't run": one weak line, never a red box.
fn failed(p: &Pal) -> El {
    text(opencode_i18n::t!("rune.viz.failed")).key("viz-failed").font(style::UI_SMALL).color(p.faint)
}

/// The hover-revealed "View source" toggle, at the card's top right.
fn toggle<S: TimelineHost>(p: &Pal, key: u64) -> El {
    let label = opencode_i18n::t!("rune.viz.source");
    let button = el()
        .key("viz-source-toggle")
        .h(22.0)
        .px(8.0)
        .radius(5.0)
        .center_y()
        .role("button")
        .label_static(label)
        .help(label)
        .fill(p.bg_base)
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(style::INSTANT, style::INSTANT)
        .on_press_tx(move |s: &mut S, tx| {
            disclosure::toggle_expanded(s, &source_key(key));
            tx.live_only();
        })
        .child(text(label).font(style::UI_SMALL).color(p.muted));
    style::hover_reveal(button)
}

/// The fence as the code block it arrived as, under the visual.
fn source_view<S: TimelineHost>(p: &Pal, key: u64, source: &str, width: f32) -> El {
    let body = format!("```js\n{}\n```", source.trim_end());
    crate::style::markdown_styled::<S, _>(
        p,
        &body,
        0.0,
        false,
        crate::style::markdown_style(p, p.text, width),
        Vec::<(Range<usize>, rune_kit::Highlight)>::new(),
        Vec::new(),
        None,
        &[],
        None,
        None,
    )
    .key(format!("viz-source-{key}"))
    .w_full()
}

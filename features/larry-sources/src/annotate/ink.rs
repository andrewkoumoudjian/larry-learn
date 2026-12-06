//! Ink, and the drag that draws it.
//!
//! The page is the canvas. One layer ([`ink_layer`]) takes the pointer for every drawing tool, so a
//! stroke, a rub and a selection never fight over it:
//!
//! ```text
//! Select      Down ──► Highlighting ── Up ──► the layer reads page_text, posts Event::Select
//!             (the default tool: the page is a bitmap, so this is how a passage is selected)
//! Highlight   the same, for a reader who reached for the marker first
//! Pen         Down ──► Drawing ── Up ──► Grouping ── Due (1.2 s) ──► Effect::Save
//!                                        └── Down on the same page in time: joins the group
//! Eraser      Down/Move ──► Erasing ── Effect::Delete for each drawing it rubs
//! ```
//!
//! **Coordinates.** Everything the pointer reports is a **fraction of the page box** (`0.0..=1.0`, x
//! right, y down, top-left origin), because that is what the record stores and what makes ink scale
//! with the zoom (`LIBRARY_FORMAT.md` §13.1). The layer converts: a drag's `g.x / drawn_w`, a stroke's
//! outline back out through the element's size.
//!
//! **One annotation per stroke group.** A pen-up waits [`JOIN`] seconds before it is written, so a
//! word drawn in four strokes is one record, one row in the Notes list, one thing to erase. A page
//! turn or a closing tab calls [`Ink::close`], which writes at once.
//!
//! **Smoothing** is [`outline`]: the `freedraw` crate (perfect-freehand's Rust port, MIT) turns the
//! points into a tapered polygon with round caps; [`outline_port`], a minimal port of the same
//! outline, draws what the crate hands back too little of (a tap, a one-sample stroke).
//!
//! **The layer reads, the machine decides.** A rub's hits and a drag's characters need the record set
//! and the page's text, which only the host has, so the layer computes them (it has the host) and
//! posts them; every state and the effects a stroke raises live in [`step`].

use larry_library::annotations::{Annotation, AnnotationKind, Author, InkColor, Stroke};
use larry_library::source_link::SourceTarget;
use rune::machine::{Attempt, Effects, Seq};

use crate::annotate::overlay::point_rects;
use crate::annotate::Selection;


/// How long a pen-up waits for another stroke on the same page before its group is written.
pub const JOIN: f64 = 1.2;

/// The nib, as a fraction of the page's width: about 2 pt on a letter page, a fine pen.
pub const NIB: f32 = 0.0035;

/// How far around the eraser's point it rubs, as a fraction of the page's width.
pub const ERASER: f32 = 0.012;

/// How much of a drawing Ask Larry crops around it, as a fraction of its own box: 4%.
pub const ASK_PAD: f32 = 0.04;

/// The tool the layer is in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ToolState {
    /// The pointer belongs to the viewer.
    #[default]
    Select,
    /// Drag to select text: the layer reads the range and opens the bar on it.
    Highlight,
    /// Draw, in `color`.
    Pen {
        /// Which ink.
        color: InkColor,
    },
    /// Rub drawings out.
    Eraser,
}

impl ToolState {
    /// Whether the drag draws: Pen and Eraser. Select and Highlight read a range instead, and every
    /// tool takes the drag — the page is a bitmap, so there is no other way to select words on it.
    pub fn draws(self) -> bool {
        !matches!(self, ToolState::Select)
    }

    /// The nib's ink, when the pen is on.
    pub fn ink(self) -> Option<InkColor> {
        match self {
            ToolState::Pen { color } => Some(color),
            _ => None,
        }
    }
}

/// Where a drag is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum InkState {
    /// Nothing under the pointer.
    #[default]
    Idle,
    /// A stroke is being drawn; `done` are the strokes already in this group.
    Drawing {
        /// The page.
        page: u32,
        /// The group's finished strokes.
        done: Vec<Stroke>,
        /// The stroke under the pointer.
        stroke: Stroke,
    },
    /// Pen up: the group is written unless another stroke joins it within [`JOIN`].
    Grouping {
        /// The page.
        page: u32,
        /// The group.
        strokes: Vec<Stroke>,
        /// The frame clock it is written at.
        due: f64,
        /// Which write it will be, so a `Saved` for another one is ignored.
        attempt: Attempt,
    },
    /// The eraser is down on `page`.
    Erasing {
        /// The page.
        page: u32,
    },
    /// A selection drag from `from` to `to`, both page fractions.
    Highlighting {
        /// The page.
        page: u32,
        /// Where the drag started.
        from: [f32; 2],
        /// Where the pointer is now.
        to: [f32; 2],
    },
}

impl InkState {
    /// The page it is on, when it is on one.
    pub fn page(&self) -> Option<u32> {
        match self {
            InkState::Idle => None,
            InkState::Drawing { page, .. }
            | InkState::Grouping { page, .. }
            | InkState::Erasing { page }
            | InkState::Highlighting { page, .. } => Some(*page),
        }
    }

    /// The strokes on `page` that are not written yet: the group being drawn.
    pub fn pending(&self, page: u32) -> Vec<Stroke> {
        match self {
            InkState::Drawing { page: on, done, stroke } if *on == page => {
                let mut out = done.clone();
                if !stroke.points.is_empty() {
                    out.push(stroke.clone());
                }
                out
            }
            InkState::Grouping { page: on, strokes, .. } if *on == page => strokes.clone(),
            _ => Vec::new(),
        }
    }

    /// The live selection, `(from, to)`, when a highlight drag is on `page`.
    pub fn selecting(&self, page: u32) -> Option<([f32; 2], [f32; 2])> {
        match self {
            InkState::Highlighting { page: on, from, to } if *on == page => Some((*from, *to)),
            _ => None,
        }
    }

    /// A group is waiting to be written.
    pub fn grouping(&self) -> bool {
        matches!(self, InkState::Grouping { .. })
    }
}

/// What happened on the layer. Coordinates are page fractions; pressure is `0.0..=1.0`.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The pointer pressed on `page` at `at`.
    Down {
        /// The page under the pointer.
        page: u32,
        /// Where.
        at: [f32; 2],
        /// The pen's pressure.
        pressure: f32,
        /// The frame clock.
        now: f64,
    },
    /// The pointer moved to `at`.
    Move {
        /// Where.
        at: [f32; 2],
        /// The pen's pressure.
        pressure: f32,
    },
    /// The pointer let go at `at`.
    Up {
        /// Where.
        at: [f32; 2],
        /// The pen's pressure.
        pressure: f32,
        /// The frame clock.
        now: f64,
    },
    /// The eraser touched these drawings: the layer read the hits, the machine decides what it does
    /// with them.
    Erase {
        /// The ids under the point.
        ids: Vec<String>,
    },
    /// Escape, a page turn, or the pointer leaving the page: what is drawn lands.
    Cancel,
    /// The joining window ran out.
    Due {
        /// The frame clock.
        now: f64,
    },
    /// The pen's ink changed.
    Ink(InkColor),
}

/// What the layer asks the host to do. I/O only: nothing is performed here.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Write the group as one ink annotation (`kind: ink`).
    Save(Box<Annotation>),
    /// The eraser took this drawing.
    Delete(String),
    /// Ask Larry about a drawing: a crop of the page.
    AskRegion(Box<AskRegion>),
}

/// A drawing put to Larry: the page, the box to crop (page fractions, padded [`ASK_PAD`]), and the
/// place it is (`larry-src:`), so the tutor knows which page the picture is of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AskRegion {
    /// The source id.
    pub source: String,
    /// The 1-based PDF page.
    pub page: u32,
    /// The crop, as page fractions.
    pub rect: [f32; 4],
    /// `larry-src:<source>#page=<page>`.
    pub link: String,
}

impl AskRegion {
    /// The region a drawing covers, or `None` for a record with no strokes.
    pub fn of(annotation: &Annotation) -> Option<Self> {
        let page = annotation.page?;
        let rect = annotation.ink_bounds(ASK_PAD)?;
        let link = SourceTarget { page: Some(page), ..SourceTarget::source(annotation.source.clone()) }.to_link();
        Some(Self { source: annotation.source.clone(), page, rect, link })
    }
}

/// The layer's storage: the tool, where the drag is, and the attempt counter.
#[derive(Default)]
pub struct Ink {
    /// What a drag means right now.
    pub tool: ToolState,
    /// Where the drag is.
    pub state: InkState,
    seq: Seq,
}

impl Ink {
    /// Choose a tool. A waiting group is left to the join window: another pen stroke on the same
    /// page joins it, anything else lets it be written on its own deadline.
    pub fn set_tool(&mut self, tool: ToolState) {
        self.tool = tool;
    }

    /// Write what is drawn, now: a page turn, a tab closing, or the window going away.
    pub fn close(&mut self, source: &str) -> Effects<Effect> {
        match std::mem::take(&mut self.state) {
            InkState::Grouping { page, strokes, .. } => write(source, page, strokes),
            InkState::Drawing { page, mut done, stroke } => {
                if !stroke.points.is_empty() {
                    done.push(stroke);
                }
                write(source, page, done)
            }
            other => {
                self.state = other;
                Effects::none()
            }
        }
    }

    /// Step the machine with one event from the layer.
    pub fn step(&mut self, event: Event, source: &str) -> Effects<Effect> {
        if let Event::Ink(color) = event {
            self.set_tool(ToolState::Pen { color });
            return Effects::none();
        }
        step(&mut self.seq, self.tool, &mut self.state, event, source)
    }
}

/// The transition function.
pub fn step(seq: &mut Seq, tool: ToolState, state: &mut InkState, event: Event, source: &str) -> Effects<Effect> {
    match event {
        Event::Ink(_) => Effects::none(),
        Event::Due { now } => match state {
            InkState::Grouping { page, strokes, due, .. } if now + 1e-3 >= *due => {
                let (page, strokes) = (*page, strokes.clone());
                *state = InkState::Idle;
                write(source, page, strokes)
            }
            _ => Effects::none(),
        },
        Event::Down { page, at, pressure, now } => {
            // A pen stroke on the same page inside the window joins the group that is waiting;
            // anything else writes that group first, so no stroke is ever lost to a tool change.
            let joins = matches!(tool, ToolState::Pen { .. })
                && matches!(&*state, InkState::Grouping { page: open, due, .. } if *open == page && now + 1e-3 < *due);
            let mut effects = Effects::none();
            let mut waiting: Option<Vec<Stroke>> = None;
            if let InkState::Grouping { page: open, strokes, .. } = std::mem::take(state) {
                if joins {
                    waiting = Some(strokes);
                } else {
                    effects = write(source, open, strokes);
                }
            }
            *state = match tool {
                // Select reads a range as the marker does: a press on the page is the start of a
                // selection either way, and Select is the tool the layer is in by default.
                ToolState::Select | ToolState::Highlight => InkState::Highlighting { page, from: at, to: at },
                ToolState::Eraser => InkState::Erasing { page },
                ToolState::Pen { color } => InkState::Drawing {
                    page,
                    done: waiting.unwrap_or_default(),
                    stroke: Stroke::new([[at[0], at[1], pressure.clamp(0.0, 1.0)]], NIB, color),
                },
            };
            effects
        }
        Event::Move { at, pressure } => match state {
            InkState::Drawing { stroke, .. } => {
                push_point(stroke, at, pressure);
                Effects::none()
            }
            InkState::Highlighting { to, .. } => {
                *to = at;
                Effects::none()
            }
            _ => Effects::none(),
        },
        Event::Up { at, pressure, now } => match std::mem::take(state) {
            InkState::Drawing { page, mut done, mut stroke } => {
                push_point(&mut stroke, at, pressure);
                done.push(stroke);
                *state = InkState::Grouping { page, strokes: done, due: now + JOIN, attempt: seq.next() };
                Effects::none()
            }
            InkState::Highlighting { .. } | InkState::Erasing { .. } => Effects::none(),
            other => {
                *state = other;
                Effects::none()
            }
        },
        Event::Erase { ids } => {
            // A rub only counts while the eraser is the tool that is down.
            if !matches!(state, InkState::Erasing { .. }) {
                return Effects::none();
            }
            ids.into_iter().fold(Effects::none(), |mut effects, id| {
                effects.push(Effect::Delete(id));
                effects
            })
        }
        Event::Cancel => match std::mem::take(state) {
            // A waiting group lands; a stroke still under the pointer is dropped, because a cancel
            // means the pointer left rather than the pen lifting.
            InkState::Grouping { page, strokes, .. } => write(source, page, strokes),
            _ => Effects::none(),
        },
    }
}

/// Append a sample to the live stroke, skipping a pointer that has not moved.
fn push_point(stroke: &mut Stroke, at: [f32; 2], pressure: f32) {
    let moved = stroke
        .points
        .last()
        .is_none_or(|last| (last[0] - at[0]).abs() > 5e-4 || (last[1] - at[1]).abs() > 5e-4);
    if moved {
        stroke.points.push([at[0], at[1], pressure.clamp(0.0, 1.0)]);
    }
}

/// One group, as one record: `kind: ink`, no quote, its strokes in page fractions.
fn write(source: &str, page: u32, strokes: Vec<Stroke>) -> Effects<Effect> {
    let strokes: Vec<Stroke> = strokes.into_iter().filter(|stroke| !stroke.points.is_empty()).collect();
    if strokes.is_empty() {
        return Effects::none();
    }
    let mut target = SourceTarget::source(source);
    target.page = Some(page.max(1));
    let annotation = Annotation::new(AnnotationKind::Ink, Author::Learner, source, &target).with_strokes(strokes);
    Effects::one(Effect::Save(Box::new(annotation)))
}

/// The drawings a rub at `at` touches: every ink annotation on `page` whose box, grown by [`ERASER`],
/// holds the point.
pub fn erased(annotations: &[Annotation], source: &str, page: u32, at: [f32; 2]) -> Vec<String> {
    annotations
        .iter()
        .filter(|annotation| annotation.is_ink() && annotation.page == Some(page) && same_source(&annotation.source, source))
        .filter(|annotation| {
            annotation
                .ink_bounds(ERASER)
                .is_some_and(|bounds| at[0] >= bounds[0] && at[0] <= bounds[2] && at[1] >= bounds[1] && at[1] <= bounds[3])
        })
        .map(|annotation| annotation.id.clone())
        .collect()
}

/// The selection a highlight drag makes: the reading-order range between the characters nearest the
/// drag's ends, its text, and the line rects the drag covered.
///
/// `drawn` is the page element's size, so the bar lands at the selection's top-left corner; the rects
/// themselves are PDF points, as [`Selection`] stores them.
pub fn selection(
    source: &str,
    page: u32,
    from: [f32; 2],
    to: [f32; 2],
    text_boxes: &[(char, [f32; 4])],
    page_points: [f32; 2],
    drawn: [f32; 2],
) -> Option<Selection> {
    let (start, end) = covered(text_boxes, from, to)?;
    let text: String = text_boxes[start..=end].iter().map(|(ch, _)| *ch).collect();
    if text.trim().is_empty() {
        return None;
    }
    let rects = lines(&text_boxes[start..=end].iter().map(|(_, rect)| *rect).collect::<Vec<_>>());
    let first = rects.first()?;
    Some(
        Selection::new(source, text)
            .on_page(page, point_rects(&rects, page_points))
            .at([first[0] * drawn[0], first[1] * drawn[1]]),
    )
}

/// The reading-order range between the characters nearest `from` and `to`, inclusive.
pub fn covered(text_boxes: &[(char, [f32; 4])], from: [f32; 2], to: [f32; 2]) -> Option<(usize, usize)> {
    let first = nearest(text_boxes, from)?;
    let last = nearest(text_boxes, to)?;
    Some((first.min(last), first.max(last)))
}

/// The index of the character whose box holds `at`, or the nearest one by its centre.
pub fn nearest(text_boxes: &[(char, [f32; 4])], at: [f32; 2]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (index, (_, rect)) in text_boxes.iter().enumerate() {
        if at[0] >= rect[0] && at[0] <= rect[2] && at[1] >= rect[1] && at[1] <= rect[3] {
            return Some(index);
        }
        let (cx, cy) = ((rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0);
        let distance = (cx - at[0]).powi(2) + (cy - at[1]).powi(2);
        if best.is_none_or(|(held, _)| distance < held) {
            best = Some((distance, index));
        }
    }
    best.map(|(_, index)| index)
}

/// Boxes merged into the lines they share: a run whose vertical centre is within half a line of the
/// one before it, unioned on x. In reading order.
pub fn lines(rects: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::new();
    for rect in rects {
        let middle = (rect[1] + rect[3]) / 2.0;
        let height = (rect[3] - rect[1]).abs().max(1e-4);
        match out.last_mut() {
            Some(held) if ((held[1] + held[3]) / 2.0 - middle).abs() <= height * 0.5 => {
                held[0] = held[0].min(rect[0]);
                held[1] = held[1].min(rect[1]);
                held[2] = held[2].max(rect[2]);
                held[3] = held[3].max(rect[3]);
            }
            _ => out.push(*rect),
        }
    }
    out
}

/// The stroke's outline: a polygon round the points, tapering with pressure, with round caps.
///
/// `freedraw` draws it — a Rust port of perfect-freehand, MIT, in this crate's dependencies for its
/// one call — with thinning fixed at `0.55` and no simulated pressure, because the record carries the
/// pen's real press. [`outline_port`] takes over when the crate hands back fewer than three points
/// (a tap, a one-sample stroke), so a dot is still a dot.
pub fn outline(points: &[[f32; 3]], width: f32) -> Vec<[f32; 2]> {
    let input: Vec<freedraw::InputPoint> = points
        .iter()
        .map(|point| freedraw::InputPoint::Array([f64::from(point[0]), f64::from(point[1])], Some(f64::from(point[2].clamp(0.0, 1.0)))))
        .collect();
    let options = freedraw::StrokeOptions {
        // The caller's own width, in its own space: a page drawn at the zoom's pixels passes points,
        // and Ask Larry's crop passes page fractions (`NIB`, 0.0035 of the page). A floor of `0.6`
        // here would turn that hairline into a bar two-thirds of the page wide.
        size: Some(f64::from(width.max(1e-4))),
        thinning: Some(0.55),
        smoothing: Some(0.5),
        streamline: Some(0.5),
        simulate_pressure: Some(false),
        last: Some(true),
        closed: Some(false),
        ..freedraw::StrokeOptions::default()
    };
    let smooth = freedraw::get_stroke(&input, &options);
    if smooth.len() >= 3 {
        return smooth.iter().map(|point| [point[0] as f32, point[1] as f32]).collect();
    }
    outline_port(points, width)
}

/// The outline without the crate: a minimal perfect-freehand port, kept as the fallback.
///
/// The nib's radius at a sample is half the width, scaled by the pressure (`0.45` at a feather
/// touch, `1.0` at full); each sample is offset along the stroke's normal; the ends are closed with a
/// half-turn of the nib, so a stroke ends as a pen's does.
pub fn outline_port(points: &[[f32; 3]], width: f32) -> Vec<[f32; 2]> {
    let width = width.max(1e-4);
    let radius = |index: usize| width / 2.0 * (0.45 + 0.55 * points[index][2].clamp(0.0, 1.0));
    match points.len() {
        0 => Vec::new(),
        1 => disc([points[0][0], points[0][1]], width / 2.0),
        count => {
            let mut left: Vec<[f32; 2]> = Vec::with_capacity(count + 12);
            let mut right: Vec<[f32; 2]> = Vec::with_capacity(count + 12);
            for index in 0..count {
                let (prev, next) = (points[index.saturating_sub(1)], points[(index + 1).min(count - 1)]);
                let (dx, dy) = (next[0] - prev[0], next[1] - prev[1]);
                let span = (dx * dx + dy * dy).sqrt().max(1e-6);
                let (nx, ny) = (-dy / span, dx / span);
                let r = radius(index);
                let (x, y) = (points[index][0], points[index][1]);
                left.push([x + nx * r, y + ny * r]);
                right.push([x - nx * r, y - ny * r]);
            }
            let mut polygon = left;
            polygon.extend(cap(points[count - 1], points[count - 2], radius(count - 1), false));
            polygon.extend(right.into_iter().rev());
            polygon.extend(cap(points[0], points[1], radius(0), true));
            polygon
        }
    }
}

/// A half-turn of the nib at `at`, from one side of the stroke to the other.
fn cap(at: [f32; 3], towards: [f32; 3], radius: f32, start: bool) -> Vec<[f32; 2]> {
    const STEPS: i32 = 6;
    let (dx, dy) = (at[0] - towards[0], at[1] - towards[1]);
    let base = dy.atan2(dx);
    let turn = if start { 1.0 } else { -1.0 };
    (1..STEPS)
        .map(|step| {
            let angle = base + turn * (std::f32::consts::PI * step as f32 / STEPS as f32);
            [at[0] + radius * angle.cos(), at[1] + radius * angle.sin()]
        })
        .collect()
}

/// A dot: a full turn, for a tap with no travel.
fn disc(at: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    const STEPS: usize = 12;
    (0..STEPS)
        .map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / STEPS as f32;
            [at[0] + radius * angle.cos(), at[1] + radius * angle.sin()]
        })
        .collect()
}


pub mod view;

pub use view::{ink_color, ink_layer, tools_bar};

/// Whether two source ids name the same file, with or without a leading `sources/`.
fn same_source(stored: &str, wanted: &str) -> bool {
    fn key(source: &str) -> &str {
        let source = source.trim().trim_start_matches('/');
        source.strip_prefix("sources/").unwrap_or(source)
    }
    key(stored) == key(wanted)
}

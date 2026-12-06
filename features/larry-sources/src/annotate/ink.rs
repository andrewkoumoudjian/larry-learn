//! Ink, and the drag that draws it.
//!
//! The page is the canvas. One layer ([`ink_layer`]) takes the pointer for every drawing tool, so a
//! stroke, a rub and a selection never fight over it:
//!
//! ```text
//! Select      the layer takes no drag; the viewer keeps its pointer
//! Highlight   Down ──► Highlighting ── Up ──► the layer reads page_text, posts Event::Select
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
//! **Smoothing** is [`outline`]: a minimal perfect-freehand outline (a tapered polygon round the
//! points, with round caps), because the `freedraw` crate is not vendored here and the registry is not
//! reachable from the build sandbox. It is the reference's behaviour on the shapes a page takes — a
//! thin slow line, a fat fast one, a dot — in about seventy lines.
//!
//! **The layer reads, the machine decides.** A rub's hits and a drag's characters need the record set
//! and the page's text, which only the host has, so the layer computes them (it has the host) and
//! posts them; every state and the effects a stroke raises live in [`step`].

use larry_library::annotations::{Annotation, AnnotationKind, Author, InkColor, Stroke};
use larry_library::source_link::SourceTarget;
use opencode_ui::palette::{Pal, over};
use opencode_ui::style::UI_SMALL;
use rune::machine::{Attempt, Effects, Seq};
use rune::{Anim, Color, Drag, El, Phase, Shape, Tx, canvas_with, el, row, text};

use crate::annotate::overlay::point_rects;
use crate::annotate::state::Event as SelectionEvent;
use crate::annotate::{AnnotateHost, Selection};

const INSTANT: Anim = Anim::INSTANT;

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
    /// Whether this layer takes the drag.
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
                ToolState::Select => InkState::Idle,
                ToolState::Highlight => InkState::Highlighting { page, from: at, to: at },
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
/// A minimal perfect-freehand port: the nib's radius at a sample is half the width, scaled by the
/// pressure (`0.45` at a feather touch, `1.0` at full); each sample is offset along the stroke's
/// normal; and the ends are closed with a half-turn of the nib, so a stroke ends as a pen's does.
pub fn outline(points: &[[f32; 3]], width: f32) -> Vec<[f32; 2]> {
    let width = width.max(0.6);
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

/// A named ink as a palette colour: the page's own ink for graphite, and the theme's syntax colours
/// for red and green — hue appears only where the learner put it (DESIGN.md §2).
pub fn ink_color(p: &Pal, ink: InkColor) -> Color {
    // Ink lies on the page, and the page is paper in either theme: the light palette's inks, so a
    // stroke drawn in the dark theme is not white on white.
    let _ = p;
    let p = opencode_ui::palette::pal(false);
    match ink {
        InkColor::Graphite => p.text,
        InkColor::Accent => p.accent,
        InkColor::Red => p.diff_del,
        InkColor::Green => p.diff_add,
    }
}

/// Every stroke's points, in the element's own points.
fn element_points(points: &[[f32; 3]], drawn: [f32; 2]) -> Vec<[f32; 3]> {
    points.iter().map(|point| [point[0] * drawn[0], point[1] * drawn[1], point[2]]).collect()
}

/// The ink layer over a page: every drawing, the group still being drawn, the live selection, and the
/// drag.
///
/// `drawn_w`/`drawn_h` are the page element's size in points: the layer covers exactly it, and a press
/// is a fraction (`g.x / drawn_w`). With Select on, the layer takes no drag and the viewer's own
/// pointer behaviour is untouched.
pub fn ink_layer<H: AnnotateHost + 'static>(
    host: &H,
    p: &Pal,
    source: &str,
    page: u32,
    drawn_w: f32,
    drawn_h: f32,
) -> El {
    let tool = host.ink().tool;
    let drawn = [drawn_w.max(1.0), drawn_h.max(1.0)];
    let mut inked: Vec<(Stroke, Color)> = host
        .annotations()
        .iter()
        .filter(|annotation| annotation.is_ink() && annotation.page == Some(page) && same_source(&annotation.source, source))
        .flat_map(|annotation| annotation.strokes.iter().map(move |stroke| (stroke.clone(), ink_color(p, stroke.color))))
        .collect();
    for stroke in host.ink().state.pending(page) {
        let color = ink_color(p, stroke.color);
        inked.push((stroke, color));
    }
    let canvas = canvas_with(move |[w, h], _scale| {
        let mut shape = Shape::new();
        for (stroke, color) in &inked {
            let points = element_points(&stroke.points, [w, h]);
            let polygon = outline(&points, stroke.width * w);
            if polygon.len() >= 3 {
                shape = shape.fill(polygon, *color);
            }
        }
        shape
    })
    .key("ink-canvas")
    .absolute(0.0, 0.0)
    .size(drawn[0], drawn[1]);
    let mut layer = el()
        .key("ink-layer")
        .absolute(0.0, 0.0)
        .size(drawn[0], drawn[1])
        .child(canvas)
        .children(wash(p, host, source, page, drawn));
    if tool.draws() {
        let owned = source.to_owned();
        layer = layer.on_drag(move |s: &mut H, g: &mut Drag, tx: &mut Tx| drag(s, g, tx, &owned, page, drawn));
    }
    layer
}

/// The live selection wash: the lines the current highlight drag covers.
fn wash<H: AnnotateHost + 'static>(p: &Pal, host: &H, source: &str, page: u32, drawn: [f32; 2]) -> Vec<El> {
    let Some((from, to)) = host.ink().state.selecting(page) else {
        return Vec::new();
    };
    let Some(boxes) = host.page_text(source, page) else {
        return Vec::new();
    };
    let Some((start, end)) = covered(boxes, from, to) else {
        return Vec::new();
    };
    let tint = over(p.bg_base, p.accent, 0.18);
    lines(&boxes[start..=end].iter().map(|(_, rect)| *rect).collect::<Vec<_>>())
        .into_iter()
        .enumerate()
        .map(|(index, rect)| {
            el().key(format!("ink-wash-{index}"))
                .absolute(rect[0] * drawn[0], rect[1] * drawn[1])
                .size(((rect[2] - rect[0]) * drawn[0]).max(1.0), ((rect[3] - rect[1]) * drawn[1]).max(1.0))
                .radius(2.0)
                .fill(tint)
        })
        .collect()
}

/// The drag, as the machine's events. The eraser's hits and the selection's characters are read here,
/// because only the host has them; every state stays in [`step`].
fn drag<H: AnnotateHost + 'static>(s: &mut H, g: &mut Drag, tx: &mut Tx, source: &str, page: u32, drawn: [f32; 2]) {
    tx.instant();
    let at = [(g.x / drawn[0]).clamp(0.0, 1.0), (g.y / drawn[1]).clamp(0.0, 1.0)];
    let now = tx.clock();
    let tool = s.ink().tool;
    match g.phase {
        Phase::Down => {
            s.post_ink(source, Event::Down { page, at, pressure: 1.0, now });
            if tool == ToolState::Eraser {
                rub(s, source, page, at);
            }
            if tool.ink().is_some() {
                // The group's deadline, so a stroke is written even if the pointer never moves again.
                tx.wake_at(now + JOIN);
            }
        }
        Phase::Move => {
            s.post_ink(source, Event::Move { at, pressure: 1.0 });
            if tool == ToolState::Eraser {
                rub(s, source, page, at);
            }
        }
        Phase::Up => {
            let from = s.ink().state.selecting(page).map(|(from, _)| from);
            let settled = match (tool, from) {
                (ToolState::Highlight, Some(from)) => {
                    let boxes = s.page_text(source, page).map(<[(char, [f32; 4])]>::to_vec);
                    let points = s.page_points(source);
                    boxes.and_then(|boxes| selection(source, page, from, at, &boxes, points, drawn))
                }
                _ => None,
            };
            s.post_ink(source, Event::Up { at, pressure: 1.0, now });
            if let Some(selection) = settled {
                s.post(SelectionEvent::Select(selection));
            }
            if tool.ink().is_some() {
                tx.wake_at(now + JOIN);
            }
        }
    }
}

/// The eraser's hit test, posted as the ids it found.
fn rub<H: AnnotateHost + 'static>(s: &mut H, source: &str, page: u32, at: [f32; 2]) {
    let ids = erased(s.annotations(), source, page, at);
    if !ids.is_empty() {
        s.post_ink(source, Event::Erase { ids });
    }
}

/// The viewer toolbar's tool control: Select · Highlight · Pen · Eraser, and the four inks while the
/// pen is on. The same 25 pt faces the bar's other levers use (`view/toolbar.rs`), with words where a
/// glyph would be, because a mode has to be readable at a glance.
pub fn tools_bar<H: AnnotateHost + 'static>(host: &H, p: &Pal) -> El {
    let tool = host.ink().tool;
    let mut line = row().key("sources-tools").h(28.0).gap(2.0).center_y();
    for (state, label) in [
        (ToolState::Select, "Select"),
        (ToolState::Highlight, "Highlight"),
        (ToolState::Pen { color: tool.ink().unwrap_or_default() }, "Pen"),
        (ToolState::Eraser, "Eraser"),
    ] {
        let on = std::mem::discriminant(&tool) == std::mem::discriminant(&state);
        line = line.child(toggle::<H>(p, label, on, state));
    }
    if let Some(color) = tool.ink() {
        let mut swatches = row().key("sources-inks").gap(2.0).pl(6.0).center_y();
        for ink in InkColor::ALL {
            swatches = swatches.child(swatch::<H>(p, ink, ink == color));
        }
        line = line.child(swatches);
    }
    line
}

/// One tool: a 25 pt face, the row's own fill while it is the tool, the pointer's otherwise.
fn toggle<H: AnnotateHost + 'static>(p: &Pal, label: &'static str, on: bool, tool: ToolState) -> El {
    el().key(format!("sources-tool-{}", label.to_lowercase()))
        .h(25.0)
        .px(8.0)
        .radius(5.0)
        .center_y()
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(label)
        .help(label.to_owned())
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            s.set_tool(tool);
        })
        .child(text(label).font(UI_SMALL).color(if on { p.text } else { p.faint }))
}

/// One ink: a 12 pt dot in the ink itself, on a 20 pt face ringed while it is the pen's.
fn swatch<H: AnnotateHost + 'static>(p: &Pal, ink: InkColor, on: bool) -> El {
    let color = ink_color(p, ink);
    el().key(format!("sources-ink-{}", ink.as_str()))
        .size(20.0, 20.0)
        .center()
        .radius(4.0)
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .role("button")
        .label(ink.as_str())
        .help(ink.as_str().to_owned())
        .on_press_tx(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            s.set_tool(ToolState::Pen { color: ink });
        })
        .child(el().key("sources-ink-dot").size(12.0, 12.0).radius(6.0).fill(color))
}

/// Whether two source ids name the same file, with or without a leading `sources/`.
fn same_source(stored: &str, wanted: &str) -> bool {
    fn key(source: &str) -> &str {
        let source = source.trim().trim_start_matches('/');
        source.strip_prefix("sources/").unwrap_or(source)
    }
    key(stored) == key(wanted)
}

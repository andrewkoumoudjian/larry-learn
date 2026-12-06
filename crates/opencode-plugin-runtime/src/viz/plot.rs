//! `ui.plot`: a quiet textbook figure — two axes with a faint grid, `UI_SMALL` tick and axis text,
//! and `fn`, `points`, `vectors`, `area` and `marker` series. Not a dashboard: one ink, one accent,
//! thin strokes and generous margins.

use opencode_ui::palette::Pal;
use rune::{Color, El, Shape, canvas_with, el};
use rune_psychoscript::{Data, NodeArgs};

use super::sketch::Sketch;
use super::{Across, Down, Place, dash, decimals, figure_text, label, num, pair, palette, points, range};

/// The figure's margins in points: the y tick gutter, the room a y axis name takes at the top,
/// the space past the last x tick, and the x tick gutter plus the x axis name under it.
const LEFT: f32 = 34.0;
const TOP: f32 = 26.0;
const RIGHT: f32 = 12.0;
const BOTTOM: f32 = 42.0;
/// Spines, grid lines and tick marks, in points.
const STROKE: f32 = 1.25;
const GRID: f32 = 0.75;
const TICK: f32 = 4.0;

/// Most series one plot draws, and most points one of them carries. A series' data is not a node, so
/// the §4 node budget never sees it; these are the ceilings that keep one figure's paint from
/// stalling a frame. Over one is an error with the number, never a silent truncation.
const MAX_SERIES: usize = 32;
const MAX_POINTS: usize = 1024;

/// Why a series carrying `n` points is too heavy to draw, if it is.
fn over_points(n: usize, i: usize) -> Option<String> {
    (n > MAX_POINTS).then(|| format!("ui.plot: series {i} has {n} points (limit {MAX_POINTS})"))
}

/// The width a `UI_SMALL` label of `words` takes: 12 pt type at about 0.55 em a glyph. Nothing in a
/// node measures text, so an axis name's room is reserved from the words themselves, and it never
/// draws outside the card it hangs in.
fn text_width(words: &str) -> f32 {
    words.chars().count().max(1) as f32 * 6.6
}

/// One series of the figure, in data coordinates.
enum Series {
    Area { points: Vec<[f32; 2]>, fill: Color },
    Line { points: Vec<[f32; 2]>, width: f32, color: Color, dash: Option<[f32; 2]>, dots: bool },
    Vectors { origin: Option<[f32; 2]>, tips: Vec<[f32; 2]>, width: f32, color: Color },
    Marker { at: [f32; 2], color: Color },
}

/// `ui.plot`: `x` and `y` ranges (or `"auto"`), `grid`, axis names and a tick count, over series.
pub fn plot(a: &mut NodeArgs) -> Result<El, String> {
    let pal = palette(a);
    let Data::List(items) = a.data("series").unwrap_or(Data::Nil) else {
        return Err("ui.plot needs `series`".into());
    };
    if items.len() > MAX_SERIES {
        return Err(format!("ui.plot: {} series (limit {MAX_SERIES})", items.len()));
    }
    let mut series = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let kind = item.get("kind").as_str().unwrap_or_default();
        let width = num(item.get("width")).map_or(1.5, |v| v as f32).clamp(0.5, 8.0);
        let dash = dash(item.get("dash"));
        let tone_of = |key: &str, fallback: &str| -> Result<Color, String> {
            match item.get(key).as_str() {
                Some(word) => super::tone(&pal, word).ok_or_else(|| {
                    format!(
                        "ui.plot: series {i} has an unknown `{key}` tone {word:?}; use one of {}",
                        super::TONE.join(", ")
                    )
                }),
                None => super::tone(&pal, fallback).ok_or_else(|| format!("unknown tone {fallback}")),
            }
        };
        match kind {
            "area" => {
                let fill = tone_of("fill", "grid")?;
                let data = points(item.get("points"));
                if let Some(line) = over_points(data.len(), i) {
                    return Err(line);
                }
                if data.len() >= 2 {
                    series.push(Series::Area { points: data, fill });
                }
            }
            "points" | "fn" => {
                let color = tone_of("stroke", "ink")?;
                let data = points(item.get("points"));
                if let Some(line) = over_points(data.len(), i) {
                    return Err(line);
                }
                if !data.is_empty() {
                    series.push(Series::Line {
                        dots: item.get("dots").as_bool() == Some(true) || data.len() == 1,
                        points: data,
                        width,
                        color,
                        dash,
                    });
                }
            }
            "vectors" => {
                let color = tone_of("stroke", "ink")?;
                let tips = points(item.get("vectors"));
                if let Some(line) = over_points(tips.len(), i) {
                    return Err(line);
                }
                if !tips.is_empty() {
                    series.push(Series::Vectors { origin: pair(item.get("origin")), tips, width: width * 0.9, color });
                }
            }
            "marker" => {
                let color = tone_of("stroke", "accent")?;
                let Some(at) = pair(item.get("at")) else {
                    return Err(format!("ui.plot: marker {i} needs `at`"));
                };
                series.push(Series::Marker { at, color });
            }
            "" => return Err(format!("ui.plot: series {i} needs `kind`")),
            other => return Err(format!("ui.plot: unknown series kind {other:?}")),
        }
    }
    if series.is_empty() {
        return Err("ui.plot needs at least one series with data".into());
    }
    let ticks = a.number("ticks").map_or(5, |t| t as usize).clamp(2, 9);
    // A y axis name is set to the left of the tick gutter, so the gutter grows by its width.
    let y_label = a.string("yLabel");
    let left = match y_label {
        Some(words) => LEFT + text_width(words) + 6.0,
        None => LEFT,
    };
    let xs = axis(range(a, "x"), data_range(&series, 0), ticks);
    let ys = axis(range(a, "y"), data_range(&series, 1), ticks);
    let grid = !a.get("grid").is_some_and(|_| !a.flag("grid"));
    let font = figure_text();
    let weak = pal.muted;

    let draw = {
        let series = std::mem::take(&mut series);
        let (xs, ys) = (xs.clone(), ys.clone());
        canvas_with(move |[w, h], _scale| figure(&series, &xs, &ys, pal, w, h, grid, weak))
    };
    // The words are the plot's box's children, so a fraction stop is a place in the data area and
    // a point nudge is a margin: tick text under and beside the axes, names past the last tick.
    let mut area = draw;
    let x_values = xs.values().to_vec();
    let y_values = ys.values().to_vec();
    for (i, value) in x_values.iter().enumerate() {
        let place = Place::at(xs.fraction(*value), 1.0)
            .nudge(0.0, TICK + 2.0)
            .align(Across::Middle, Down::Top);
        area = area.child(label(format!("x{i}"), place, xs.text(*value), font, weak));
    }
    for (i, value) in y_values.iter().enumerate() {
        let place = Place::at(0.0, 1.0 - ys.fraction(*value))
            .nudge(-(TICK + 3.0), 0.0)
            .align(Across::End, Down::Middle);
        area = area.child(label(format!("y{i}"), place, ys.text(*value), font, weak));
    }
    if let Some(words) = a.string("xLabel") {
        let place = Place::at(1.0, 1.0).nudge(0.0, BOTTOM - 19.0).align(Across::End, Down::Top);
        area = area.child(label("x-label".to_owned(), place, words.to_owned(), font, weak));
    }
    if let Some(words) = y_label {
        let place = Place::at(0.0, 0.0).nudge(-(TICK + 3.0), -TOP + 2.0).align(Across::End, Down::Top);
        area = area.child(label("y-label".to_owned(), place, words.to_owned(), font, weak));
    }
    // A marker's label sits just above and right of its point.
    for (i, item) in items.iter().enumerate() {
        let (Some(at), Some(words)) = (pair(item.get("at")), item.get("label").as_str()) else {
            continue;
        };
        if item.get("kind").as_str() != Some("marker") {
            continue;
        }
        let place = Place::at(xs.fraction(at[0]), 1.0 - ys.fraction(at[1]))
            .nudge(9.0, -8.0)
            .align(Across::Start, Down::Middle);
        area = area.child(label(format!("marker-{i}"), place, words.to_owned(), font, pal.text));
    }
    let aspect = a.number("aspect").map_or(2.2, |v| v as f32).clamp(0.7, 6.0);
    Ok(el()
        .w_full()
        .aspect_ratio(aspect)
        .role("img")
        .child(area.pin(Some(left), Some(TOP), Some(RIGHT), Some(BOTTOM))))
}

/// One axis: its range, its label's step, and the values it ticks.
#[derive(Clone)]
struct Axis {
    min: f32,
    max: f32,
    values: Vec<f32>,
    step: f32,
}

impl Axis {
    fn span(&self) -> f32 {
        (self.max - self.min).max(1e-6)
    }

    /// Where `value` sits across the axis: 0 at its start, 1 at its end.
    fn fraction(&self, value: f32) -> f32 {
        ((value - self.min) / self.span()).clamp(0.0, 1.0)
    }

    fn values(&self) -> &[f32] {
        &self.values
    }

    /// Tick `value` as a textbook sets it: a true minus sign, and no decimals a step does not need
    /// — `0.5` keeps its half, `3.0` drops its zero.
    fn text(&self, value: f32) -> String {
        if value.abs() < self.step * 1e-3 {
            return "0".to_owned();
        }
        let places = decimals(self.step as f64);
        let mut text = format!("{value:.places$}");
        if text.contains('.') {
            text = text.trim_end_matches('0').trim_end_matches('.').to_owned();
        }
        text.replace('-', "\u{2212}")
    }
}

/// The axis `range` asks for, or `data`'s own padded out to whole ticks.
fn axis(range: Option<[f32; 2]>, data: Option<[f32; 2]>, ticks: usize) -> Axis {
    let n = ticks.max(2) as f32;
    match range {
        Some([min, max]) => {
            // A range the script named still ticks at a step a textbook would pick (1, 2, 2.5 or 5
            // times a power of ten), and in whole numbers when its ends are whole numbers: counts
            // read 0, 2, 4, 6, never 0, 1.2, 2.4.
            let raw = ((max - min) / (n - 1.0)).max(1e-9);
            let mut step = nice(raw);
            if whole(min) && whole(max) {
                step = step.max(1.0);
            }
            let first = (min / step).ceil() * step;
            let mut values = Vec::new();
            while values.len() < MAX_TICKS {
                let value = first + step * values.len() as f32;
                if value > max + step * 1e-3 {
                    break;
                }
                values.push(value);
            }
            if values.len() < 2 {
                values = vec![min, max];
                step = max - min;
            }
            Axis { min, max, values, step }
        }
        None => {
            let [low, high] = data.unwrap_or([-1.0, 1.0]);
            let (low, high) = if high - low > 1e-6 { (low, high) } else { (low - 1.0, low + 1.0) };
            let mut step = nice((high - low) / (n - 1.0));
            if whole(low) && whole(high) {
                step = step.max(1.0);
            }
            let min = (low / step).floor() * step;
            let rounds = ((high - min) / step - 1e-4).ceil().max(n - 1.0);
            Axis { min, max: min + step * rounds, values: (0..ticks).map(|k| min + step * k as f32).collect(), step }
        }
    }
}

/// Most ticks one axis labels, however the step falls out.
const MAX_TICKS: usize = 9;

/// Whether `value` is a whole number, as a count or a year is.
fn whole(value: f32) -> bool {
    (value - value.round()).abs() < 1e-4
}

/// The step a textbook axis uses at or above `step`: 1, 2, 2.5 or 5 times a power of ten.
fn nice(step: f32) -> f32 {
    let step = step.abs().max(1e-9);
    let power = 10f32.powf(step.log10().floor());
    for multiple in [1.0, 2.0, 2.5, 5.0, 10.0] {
        if multiple * power >= step - 1e-9 {
            return multiple * power;
        }
    }
    step
}

/// `[min, max]` of every point the series carry on coordinate `axis` (0 x, 1 y), or `None`.
fn data_range(series: &[Series], axis: usize) -> Option<[f32; 2]> {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    let mut see = |p: [f32; 2]| {
        let v = p[axis];
        if v.is_finite() {
            min = min.min(v);
            max = max.max(v);
        }
    };
    for series in series {
        match series {
            Series::Area { points, .. } | Series::Line { points, .. } => points.iter().for_each(|p| see(*p)),
            Series::Vectors { origin, tips, .. } => {
                origin.iter().for_each(|p| see(*p));
                tips.iter().for_each(|p| see(*p));
            }
            Series::Marker { at, .. } => see(*at),
        }
    }
    (min <= max).then_some([min, max])
}

/// The figure itself, in the box `[w, h]` the plot was laid out in.
#[allow(clippy::too_many_arguments)]
fn figure(series: &[Series], xs: &Axis, ys: &Axis, pal: Pal, w: f32, h: f32, grid: bool, weak: Color) -> Shape {
    let mut sketch = Sketch::new();
    let at = |p: [f32; 2]| [xs.fraction(p[0]) * w, (1.0 - ys.fraction(p[1])) * h];
    if grid {
        for value in xs.values() {
            let x = xs.fraction(*value) * w;
            sketch.line(&[[x, 0.0], [x, h]], GRID, pal.border_muted, false, None);
        }
        for value in ys.values() {
            let y = (1.0 - ys.fraction(*value)) * h;
            sketch.line(&[[0.0, y], [w, y]], GRID, pal.border_muted, false, None);
        }
    }
    // The frame: two spines, with a tick outside each value the axis labels.
    sketch.line(&[[0.0, 0.0], [0.0, h + TICK]], STROKE, weak, false, None);
    sketch.line(&[[-TICK, h], [w, h]], STROKE, weak, false, None);
    for value in xs.values() {
        let x = xs.fraction(*value) * w;
        sketch.line(&[[x, h], [x, h + TICK]], STROKE, weak, false, None);
    }
    for value in ys.values() {
        let y = (1.0 - ys.fraction(*value)) * h;
        sketch.line(&[[-TICK, y], [0.0, y]], STROKE, weak, false, None);
    }
    // Areas first, under the lines they belong to, from the series to zero.
    let baseline = (1.0 - ys.fraction(0.0)) * h;
    for item in series {
        if let Series::Area { points, fill } = item {
            let mut shape: Vec<[f32; 2]> = points.iter().map(|p| at(*p)).collect();
            let first = shape[0];
            let last = *shape.last().unwrap_or(&first);
            shape.push([last[0], baseline]);
            shape.push([first[0], baseline]);
            sketch.fill(&shape, *fill);
        }
    }
    for item in series {
        match item {
            Series::Line { points, width, color, dash, dots } => {
                let shape: Vec<[f32; 2]> = points.iter().map(|p| at(*p)).collect();
                if shape.len() >= 2 {
                    sketch.line(&shape, *width, *color, false, *dash);
                }
                if *dots {
                    for point in &shape {
                        sketch.dot(*point, 2.2, *color);
                    }
                }
            }
            Series::Vectors { origin, tips, width, color } => {
                let tail = at(origin.unwrap_or([0.0, 0.0]));
                for tip in tips {
                    sketch.arrow(tail, at(*tip), *width, *color, None);
                }
            }
            Series::Marker { at: point, color } => {
                let center = at(*point);
                sketch.dot(center, 4.6, pal.bg_base);
                sketch.dot(center, 3.4, *color);
                sketch.ring(center, 5.6, 0.75, pal.border_muted);
            }
            Series::Area { .. } => {}
        }
    }
    sketch.done()
}

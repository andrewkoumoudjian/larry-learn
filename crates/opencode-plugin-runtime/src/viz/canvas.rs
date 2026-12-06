//! `ui.canvas`: a fixed-aspect vector figure in its own coordinate box, drawn on Rune's vector
//! renderer so it repaints from its laid-out size at every scale.

use opencode_ui::palette::Pal;
use rune::{Color, El, canvas_with};
use rune_psychoscript::{Data, NodeArgs};

use super::sketch::Sketch;
use super::svg::Subpath;
use super::{Across, Down, Place, dash, figure_text, label, num, pair, palette, points, quad, tone};

/// Most shapes one canvas draws, however a script built them. A figure's shapes are data inside one
/// node, so the §4 node budget never sees them; this is the ceiling that keeps one figure's paint
/// from stalling a frame. Over it is an error with the number, never a silent truncation.
const MAX_SHAPES: usize = 512;

/// A shape of the figure, in the unit box: its points are fractions of the box's width and
/// height, scaled to the element when it paints.
enum Figure {
    Stroke { points: Vec<[f32; 2]>, closed: bool, width: f32, color: Color, dash: Option<[f32; 2]> },
    Arrow { from: [f32; 2], to: [f32; 2], width: f32, color: Color, dash: Option<[f32; 2]> },
    Path { subpaths: Vec<Subpath>, stroke: Option<Color>, fill: Option<Color>, width: f32, dash: Option<[f32; 2]> },
    Circle { at: [f32; 2], r: f32, stroke: Option<(f32, Color)>, fill: Option<Color> },
    Rect { at: [f32; 2], size: [f32; 2], stroke: Option<(f32, Color)>, fill: Option<Color> },
}

/// `ui.canvas`: `viewBox` plus `line`, `arrow`, `polyline`, `path`, `circle`, `rect` and `label`
/// shapes in it. The box keeps its aspect and fills the width it is given; strokes stay 1–1.5
/// points wide, so the figure reads as a textbook figure at every size.
pub fn canvas(a: &mut NodeArgs) -> Result<El, String> {
    let pal = palette(a);
    let view = quad(&a.data("viewBox").unwrap_or(Data::Nil)).ok_or("ui.canvas needs `viewBox: [x0, y0, x1, y1]`")?;
    let (vw, vh) = (view[2] - view[0], view[3] - view[1]);
    if vw.abs() < 1e-3 || vh.abs() < 1e-3 {
        return Err("ui.canvas: `viewBox` needs a width and a height".into());
    }
    let Data::List(items) = a.data("shapes").unwrap_or(Data::Nil) else {
        return Err("ui.canvas needs `shapes`".into());
    };
    if items.len() > MAX_SHAPES {
        return Err(format!("ui.canvas: {} shapes (limit {MAX_SHAPES})", items.len()));
    }
    let up = a.flag("yUp");
    let unit = |p: [f32; 2]| -> [f32; 2] {
        let x = (p[0] - view[0]) / vw;
        let y = if up { (view[3] - p[1]) / vh } else { (p[1] - view[1]) / vh };
        [x, y]
    };
    let mut figures = Vec::new();
    let mut labels = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let kind = item.get("kind").as_str().unwrap_or_default();
        let width = num(item.get("width")).map_or(1.25, |v| v as f32).clamp(0.5, 8.0);
        let named = shape_ink(&pal, item, "stroke", i)?;
        let fill = shape_ink(&pal, item, "fill", i)?;
        let dash = dash(item.get("dash"));
        // A shape with a fill and no stroke named is hollow nothing: it draws its fill only.
        let stroke = match (named, fill) {
            (Some(color), _) => Some(color),
            (None, Some(_)) => None,
            (None, None) => Some(pal.text),
        };
        let color = stroke.unwrap_or(pal.text);
        let point = |key: &str| pair(item.get(key));
        match kind {
            "line" | "arrow" => {
                let (Some(from), Some(to)) = (point("from"), point("to")) else {
                    return Err(format!("ui.canvas: a {kind} needs `from` and `to`"));
                };
                figures.push(if kind == "line" {
                    Figure::Stroke { points: vec![unit(from), unit(to)], closed: false, width, color: stroke.unwrap_or(pal.text), dash }
                } else {
                    Figure::Arrow { from: unit(from), to: unit(to), width, color: stroke.unwrap_or(pal.text), dash }
                });
            }
            "polyline" => {
                let raw = points(item.get("points"));
                if raw.len() < 2 {
                    return Err("ui.canvas: a polyline needs two points or more".into());
                }
                figures.push(Figure::Stroke {
                    points: raw.into_iter().map(unit).collect(),
                    closed: item.get("closed").as_bool() == Some(true),
                    width,
                    color,
                    dash,
                });
            }
            "path" => {
                let Some(d) = item.get("d").as_str() else {
                    return Err("ui.canvas: a path needs `d`".into());
                };
                let subpaths: Vec<Subpath> = super::svg::parse(d)
                    .into_iter()
                    .map(|sub| Subpath {
                        points: sub.points.iter().map(|p| unit(*p)).collect(),
                        closed: sub.closed,
                    })
                    .collect();
                figures.push(Figure::Path { subpaths, stroke, fill, width, dash });
            }
            "circle" => {
                let Some(at) = point("at") else { return Err("ui.canvas: a circle needs `at`".into()) };
                let r = num(item.get("r")).map_or(3.0, |v| v as f32).abs();
                figures.push(Figure::Circle {
                    at: unit(at),
                    r: r / vw.abs(),
                    stroke: stroke.map(|color| (width, color)),
                    fill,
                });
            }
            "rect" => {
                let (Some(at), Some(size)) = (point("at"), point("size")) else {
                    return Err("ui.canvas: a rect needs `at` and `size`".into());
                };
                // A rect grows right and, in a y-up box, up from `at`, as a figure would draw it.
                let mut origin = unit(at);
                let size = [size[0] / vw, size[1] / vh];
                if up {
                    origin[1] -= size[1];
                }
                figures.push(Figure::Rect {
                    at: origin,
                    size,
                    stroke: stroke.map(|color| (width, color)),
                    fill,
                });
            }
            "label" => {
                let Some(at) = point("at") else { return Err("ui.canvas: a label needs `at`".into()) };
                let across = match item.get("anchor").as_str() {
                    Some("middle") => Across::Middle,
                    Some("end") => Across::End,
                    _ => Across::Start,
                };
                let down = match item.get("align").as_str() {
                    Some("top") => Down::Top,
                    Some("bottom") => Down::Bottom,
                    _ => Down::Middle,
                };
                let [x, y] = unit(at);
                labels.push(label(
                    if i == 0 { "label".to_owned() } else { format!("label-{i}") },
                    Place::at(x, y).align(across, down),
                    item.get("text").as_str().unwrap_or_default().to_owned(),
                    figure_text(),
                    stroke.unwrap_or(pal.text),
                ));
            }
            "" => return Err(format!("ui.canvas: shape {i} needs `kind`")),
            other => return Err(format!("ui.canvas: unknown shape kind {other:?}")),
        }
    }

    let mut out = canvas_with(move |[w, h], _scale| draw(&figures, w, h));
    out = out.aspect_ratio((vw / vh).abs()).w_full().role("img");
    for word in labels {
        out = out.child(word);
    }
    Ok(out)
}

/// The figure's shapes in the box `[width, height]` it was laid out in.
fn draw(figures: &[Figure], w: f32, h: f32) -> rune::Shape {
    let mut sketch = Sketch::new();
    let at = |p: [f32; 2]| [p[0] * w, p[1] * h];
    for figure in figures {
        match figure {
            Figure::Stroke { points, closed, width, color, dash } => {
                let points: Vec<[f32; 2]> = points.iter().map(|p| at(*p)).collect();
                sketch.line(&points, *width, *color, *closed, *dash);
            }
            Figure::Arrow { from, to, width, color, dash } => sketch.arrow(at(*from), at(*to), *width, *color, *dash),
            Figure::Path { subpaths, stroke, fill, width, dash } => {
                for sub in subpaths {
                    let points: Vec<[f32; 2]> = sub.points.iter().map(|p| at(*p)).collect();
                    if let Some(color) = fill
                        && points.len() >= 3
                    {
                        sketch.fill(&points, *color);
                    }
                    if let Some(color) = stroke {
                        sketch.line(&points, *width, *color, sub.closed, *dash);
                    }
                }
            }
            Figure::Circle { at: center, r, stroke, fill } => {
                if let Some(color) = fill {
                    sketch.dot(at(*center), r * w, *color);
                }
                if let Some((width, color)) = stroke {
                    sketch.ring(at(*center), r * w, *width, *color);
                }
            }
            Figure::Rect { at: origin, size, stroke, fill } => {
                sketch.rect([origin[0] * w, origin[1] * h, size[0] * w, size[1] * h], *fill, *stroke);
            }
        }
    }
    sketch.done()
}

/// Shape `i`'s tone prop `key`, `None` when it has none.
fn shape_ink(pal: &Pal, item: &Data, key: &str, i: usize) -> Result<Option<Color>, String> {
    match item.get(key).as_str() {
        None => Ok(None),
        Some(word) => tone(pal, word).map(Some).ok_or_else(|| {
            format!(
                "ui.canvas: shape {i} has an unknown `{key}` tone {word:?}; use one of {}",
                super::TONE.join(", ")
            )
        }),
    }
}


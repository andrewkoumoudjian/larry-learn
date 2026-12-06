//! A figure's strokes and fills, in the element's own points: dashes, arrow heads and round dots
//! on top of [`Shape`](rune::Shape), which draws polylines and polygons only.

use rune::{Color, LineCap, Shape};

/// One figure's strokes and fills, appended in paint order.
pub struct Sketch {
    shape: Shape,
}

impl Sketch {
    pub fn new() -> Sketch {
        Sketch { shape: Shape::new() }
    }

    /// The polyline through `points`, `width` points wide with round caps and joints.
    pub fn stroke(&mut self, points: &[[f32; 2]], width: f32, color: Color, closed: bool) {
        self.shape = std::mem::take(&mut self.shape).stroke_with(points.to_vec(), closed, width, LineCap::Round, color);
    }

    /// The same polyline in dashes of `[dash, gap]` points, the pattern running on across the
    /// joints as SVG's `stroke-dasharray` does.
    pub fn dashed(&mut self, points: &[[f32; 2]], width: f32, color: Color, closed: bool, dash: [f32; 2]) {
        for run in dash_runs(points, closed, dash) {
            self.stroke(&run, width, color, false);
        }
    }

    /// The polyline, dashed when `dash` is given and solid otherwise.
    pub fn line(&mut self, points: &[[f32; 2]], width: f32, color: Color, closed: bool, dash: Option<[f32; 2]>) {
        match dash {
            Some(dash) => self.dashed(points, width, color, closed, dash),
            None => self.stroke(points, width, color, closed),
        }
    }

    /// `points` filled.
    pub fn fill(&mut self, points: &[[f32; 2]], color: Color) {
        if color.a > 0.0 {
            self.shape = std::mem::take(&mut self.shape).fill(points.to_vec(), color);
        }
    }

    /// An arrow from `tail` to `tip`: its shaft, cut back so the head's point is the tip, and a
    /// filled head `head` points long and `head * 0.42` points wide on each side.
    pub fn arrow(&mut self, tail: [f32; 2], tip: [f32; 2], width: f32, color: Color, dash: Option<[f32; 2]>) {
        let Some(unit) = unit(tail, tip) else { return };
        let head = (4.0 + width * 2.6).max(5.0);
        let base = [tip[0] - unit[0] * head * 0.86, tip[1] - unit[1] * head * 0.86];
        self.line(&[tail, base], width, color, false, dash);
        let side = [-unit[1] * head * 0.42, unit[0] * head * 0.42];
        self.fill(
            &[tip, [base[0] + side[0], base[1] + side[1]], [base[0] - side[0], base[1] - side[1]]],
            color,
        );
    }

    /// A dot of radius `r`, drawn as a 20-gon so it stays round at every scale.
    pub fn dot(&mut self, center: [f32; 2], r: f32, color: Color) {
        if r <= 0.0 {
            return;
        }
        let ring: Vec<[f32; 2]> = (0..20)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / 20.0;
                [center[0] + r * angle.cos(), center[1] + r * angle.sin()]
            })
            .collect();
        self.fill(&ring, color);
    }

    /// A circle's outline, `width` points wide.
    pub fn ring(&mut self, center: [f32; 2], r: f32, width: f32, color: Color) {
        if r <= 0.0 {
            return;
        }
        let ring: Vec<[f32; 2]> = (0..28)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / 28.0;
                [center[0] + r * angle.cos(), center[1] + r * angle.sin()]
            })
            .collect();
        self.stroke(&ring, width, color, true);
    }

    /// The rectangle `[x, y, width, height]`, filled and/or outlined.
    pub fn rect(&mut self, rect: [f32; 4], fill: Option<Color>, stroke: Option<(f32, Color)>) {
        if let Some(color) = fill {
            self.shape = std::mem::take(&mut self.shape).rect(rect, color);
        }
        if let Some((width, color)) = stroke {
            let [x, y, w, h] = rect;
            self.stroke(&[[x, y], [x + w, y], [x + w, y + h], [x, y + h]], width, color, true);
        }
    }

    /// The shape, ready for `El::shape`.
    pub fn done(self) -> Shape {
        self.shape
    }
}

/// The unit vector from `from` to `to`, `None` for a zero-length segment.
pub fn unit(from: [f32; 2], to: [f32; 2]) -> Option<[f32; 2]> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = (dx * dx + dy * dy).sqrt();
    (len > f32::EPSILON).then(|| [dx / len, dy / len])
}

/// The pieces of `points`' polyline that a `[dash, gap]` pattern leaves drawn, the pattern
/// running on across vertices and, for a closed polyline, round its last joint.
fn dash_runs(points: &[[f32; 2]], closed: bool, dash: [f32; 2]) -> Vec<Vec<[f32; 2]>> {
    let (dash, gap) = (dash[0].max(0.5), dash[1].max(0.5));
    let mut runs = Vec::new();
    let mut run: Vec<[f32; 2]> = Vec::new();
    let mut drawn = true;
    let mut left = dash;
    let segments = if closed { points.len() } else { points.len().saturating_sub(1) };
    for i in 0..segments {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let Some(unit) = unit(a, b) else { continue };
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let mut at = 0.0;
        while at < len {
            let step = left.min(len - at);
            let from = [a[0] + unit[0] * at, a[1] + unit[1] * at];
            let to = [a[0] + unit[0] * (at + step), a[1] + unit[1] * (at + step)];
            if drawn {
                if run.is_empty() {
                    run.push(from);
                }
                run.push(to);
            }
            at += step;
            left -= step;
            if left <= 1e-4 {
                if drawn && run.len() >= 2 {
                    runs.push(std::mem::take(&mut run));
                } else {
                    run.clear();
                }
                drawn = !drawn;
                left = if drawn { dash } else { gap };
            }
        }
    }
    if run.len() >= 2 {
        runs.push(run);
    }
    runs
}

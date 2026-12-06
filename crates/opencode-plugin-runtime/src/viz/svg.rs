//! SVG path data's `M`, `L`, `C`, `Q` and `Z`, flattened to polylines in a figure's points: the
//! subset `ui.canvas`'s `path` shape documents. An absolute or relative command letter, further
//! argument groups after it (as SVG repeats a command), and comma or space separated numbers.
//!
//! Parsing stops at the first command outside the subset or at a malformed number and keeps the
//! subpaths parsed before it, as a browser stops at a path error.

/// One drawn piece of a `d` string: its flattened points, and whether `Z` closed it.
pub struct Subpath {
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
}

/// The subpaths of `d`, curves flattened to within a third of a point of their true position.
pub fn parse(d: &str) -> Vec<Subpath> {
    let mut reader = Reader::new(d);
    let mut out: Vec<Subpath> = Vec::new();
    let mut at = [0.0f32; 2];
    let mut start = [0.0f32; 2];
    let mut command = ' ';
    while !reader.done() {
        if let Some(c) = reader.command() {
            command = c;
            if c.eq_ignore_ascii_case(&'z') {
                if let Some(last) = out.last_mut() {
                    last.closed = true;
                }
                at = start;
                continue;
            }
        }
        let relative = command.is_ascii_lowercase();
        match command.to_ascii_uppercase() {
            'M' => {
                let Some(p) = reader.point().map(|p| place(at, relative, p)) else { break };
                at = p;
                start = p;
                out.push(Subpath { points: vec![p], closed: false });
                // A further pair after `M` is a line to, as SVG reads it.
                command = if relative { 'l' } else { 'L' };
            }
            'L' => {
                let Some(p) = reader.point().map(|p| place(at, relative, p)) else { break };
                at = p;
                push(&mut out, p);
            }
            'C' => {
                let (Some(c1), Some(c2), Some(p)) = (reader.point(), reader.point(), reader.point()) else { break };
                let (c1, c2, p) = (place(at, relative, c1), place(at, relative, c2), place(at, relative, p));
                let count = segments(at, c1, c2, p);
                for step in 1..=count {
                    push(&mut out, cubic(at, c1, c2, p, step as f32 / count as f32));
                }
                at = p;
            }
            'Q' => {
                let (Some(c), Some(p)) = (reader.point(), reader.point()) else { break };
                let (c, p) = (place(at, relative, c), place(at, relative, p));
                let from = at;
                let count = segments(from, c, c, p);
                for step in 1..=count {
                    let t = step as f32 / count as f32;
                    let u = 1.0 - t;
                    push(&mut out, [
                        u * u * from[0] + 2.0 * u * t * c[0] + t * t * p[0],
                        u * u * from[1] + 2.0 * u * t * c[1] + t * t * p[1],
                    ]);
                }
                at = p;
            }
            // Outside the subset: stop, keeping what parsed before it.
            _ => break,
        }
    }
    out
}

/// `d`'s commands and numbers, read in order.
struct Reader {
    tokens: Vec<Token>,
    at: usize,
}

impl Reader {
    fn new(d: &str) -> Reader {
        Reader { tokens: tokens(d), at: 0 }
    }

    fn done(&self) -> bool {
        self.at >= self.tokens.len()
    }

    /// The command letter here, advanced past when it is one.
    fn command(&mut self) -> Option<char> {
        match self.tokens.get(self.at) {
            Some(Token::Command(c)) => {
                let c = *c;
                self.at += 1;
                Some(c)
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f32> {
        match self.tokens.get(self.at) {
            Some(Token::Number(n)) => {
                self.at += 1;
                Some(*n)
            }
            _ => None,
        }
    }

    fn point(&mut self) -> Option<[f32; 2]> {
        let x = self.number()?;
        let y = self.number()?;
        Some([x, y])
    }
}

/// Appends `p` to the subpath being drawn, starting one when there is none.
/// `p` in absolute coordinates: relative commands count from `at`.
fn place(at: [f32; 2], relative: bool, p: [f32; 2]) -> [f32; 2] {
    if relative { [at[0] + p[0], at[1] + p[1]] } else { p }
}

fn push(out: &mut Vec<Subpath>, p: [f32; 2]) {
    match out.last_mut() {
        Some(last) => last.points.push(p),
        None => out.push(Subpath { points: vec![p], closed: false }),
    }
}

/// How many straight pieces a curve through those control points needs to stay within a third of
/// a point of it.
fn segments(a: [f32; 2], c1: [f32; 2], c2: [f32; 2], p: [f32; 2]) -> usize {
    let len = dist(a, c1) + dist(c1, c2) + dist(c2, p);
    ((len / 3.0).ceil() as usize).clamp(6, 64)
}

fn cubic(a: [f32; 2], c1: [f32; 2], c2: [f32; 2], p: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [
        b0 * a[0] + b1 * c1[0] + b2 * c2[0] + b3 * p[0],
        b0 * a[1] + b1 * c1[1] + b2 * c2[1] + b3 * p[1],
    ]
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

enum Token {
    Command(char),
    Number(f32),
}

/// `d`'s commands and numbers, in order.
fn tokens(d: &str) -> Vec<Token> {
    let bytes = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            out.push(Token::Command(c));
            i += 1;
            continue;
        }
        let start = i;
        if c == '-' || c == '+' {
            i += 1;
        }
        let mut dot = false;
        while i < bytes.len() {
            let ch = bytes[i] as char;
            if ch.is_ascii_digit() {
                i += 1;
            } else if ch == '.' && !dot {
                dot = true;
                i += 1;
            } else if (ch == 'e' || ch == 'E') && i + 1 < bytes.len() {
                i += 1;
                if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
                    i += 1;
                }
            } else {
                break;
            }
        }
        match d[start..i].parse::<f32>() {
            Ok(n) if n.is_finite() => out.push(Token::Number(n)),
            _ => break,
        }
    }
    out
}

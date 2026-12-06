//! `ui.slider`: the app's own track-and-thumb control — the one Settings' timeline scale and the
//! knobs' rows draw — with a numeric readout in tabular figures.

use opencode_ui::focus::FocusExt;
use opencode_ui::palette::token;
use rune::{Color, Drag, El, Key, Phase, Tx, el, row, text};
use rune_psychoscript::{Data, NodeArgs, Press};

use super::{decimals, figure_text, palette};

/// The thumb's diameter and the track's inset, so the thumb stays inside the control at either
/// end: half its width of the track is hidden past each end.
const THUMB: f32 = 16.0;
const ROW: f32 = 28.0;
/// The readout's column, so the words do not jump as the digits change.
const READOUT: f32 = 54.0;

/// `ui.slider`: `value` in `min`..`max` by `step`, labelled `label`, printed through `format`, and
/// reported through `onChange` as `event.value` while dragging and on every key.
pub fn slider<S: 'static>(a: &mut NodeArgs) -> Result<El, String> {
    let pal = palette(a);
    let min = a.number("min").unwrap_or(0.0);
    let max = a.number("max").unwrap_or(1.0);
    if !min.is_finite() || !max.is_finite() || max <= min {
        return Err(format!("ui.slider: `max` ({max}) must be greater than `min` ({min})"));
    }
    let step = a.number("step").filter(|s| s.is_finite() && *s > 0.0).unwrap_or((max - min) / 100.0);
    let value = snapped(a.number("value").unwrap_or(min), min, max, step);
    let fraction = ((value - min) / (max - min)) as f32;
    let words = a.string("label").unwrap_or_default().to_owned();
    let format = a.string("format").unwrap_or_default().to_owned();
    let change = a.press_later("onChange");

    let track_bg = if pal.dark { pal.layer2 } else { pal.q.layer4 };
    let accent = pal.bg_accent;
    let thumb_ink = token(pal.dark, "grey-300").unwrap_or(pal.switch_thumb);
    let track = el()
        .key("track")
        .pin(Some(THUMB / 2.0), Some(13.0), Some(THUMB / 2.0), None)
        .h(2.0)
        .radius(1.0)
        .fill(track_bg)
        .child(
            el()
                .key("progress")
                .pin(Some(0.0), Some(0.0), None, Some(0.0))
                .w_frac(fraction)
                .radius(1.0)
                .fill(accent),
        );
    let thumb = el()
        .key("thumb")
        .size(THUMB, THUMB)
        .radius(THUMB / 2.0)
        .center()
        .gradient(accent.mix(Color::WHITE, 0.2), accent)
        .border(0.5, pal.q.border_strong)
        .child(el().size(8.0, 8.0).radius(4.0).fill(thumb_ink).border(0.5, pal.q.border_strong));
    let lane = row()
        .key("lane")
        .pin(Some(0.0), Some(6.0), Some(0.0), None)
        .h(THUMB)
        .child(el().grow(fraction))
        .child(thumb)
        .child(el().grow(1.0 - fraction));

    let drag = change.clone();
    let keys = change.clone();
    let grab = value;
    let control = el()
        .key("control")
        .role("slider")
        .label(words.clone())
        .range_value(value, min, max)
        .range_step(step)
        .focusable(true)
        .focus_default(&pal)
        .grow(1.0)
        .h(ROW)
        .radius(4.0)
        .on_drag(move |s: &mut S, g: &mut Drag, tx: &mut Tx| {
            tx.instant();
            let travel = (g.w as f64 - THUMB as f64).max(1.0);
            let span = max - min;
            match g.phase {
                Phase::Down => g.data = grab as f32,
                Phase::Move => {
                    let next = snapped(g.data as f64 + g.dx as f64 / travel * span, min, max, step);
                    emit(s, tx, drag.as_ref(), next, grab);
                }
                Phase::Up => {
                    if g.cancelled() || g.dx.abs() >= 2.0 {
                        return;
                    }
                    let at = min + ((g.x as f64 - THUMB as f64 / 2.0) / travel).clamp(0.0, 1.0) * span;
                    let next = snapped(at, min, max, step);
                    emit(s, tx, drag.as_ref(), next, grab);
                }
            }
        })
        .on_key(move |s: &mut S, ev: &rune::KeyEvent, tx: &mut Tx| {
            let rtl = opencode_i18n::direction() == opencode_i18n::Direction::Rtl;
            let back = if rtl { Key::Right } else { Key::Left };
            let forward = if rtl { Key::Left } else { Key::Right };
            let next = if ev.key == back || ev.key == Key::Down {
                grab - step
            } else if ev.key == forward || ev.key == Key::Up {
                grab + step
            } else if ev.key == Key::Home {
                min
            } else if ev.key == Key::End {
                max
            } else {
                return false;
            };
            let next = snapped(next, min, max, step);
            if next == grab {
                return true;
            }
            tx.instant();
            emit(s, tx, keys.as_ref(), next, grab);
            true
        })
        .child(track)
        .child(lane);

    let mut out = row().w_full().h(ROW).gap(10.0).center_y();
    if !words.is_empty() {
        out = out.child(text(words).font(opencode_ui::style::UI).color(pal.muted).truncate().shrink().min_w(0.0));
    }
    out = out.child(control);
    out = out.child(
        row()
            .key("readout")
            .w(READOUT)
            .justify_end()
            .child(text(readout(value, step, &format)).font(figure_text()).color(pal.text)),
    );
    Ok(out)
}

/// Reports `next` through `onChange`, unless it is where the slider already is.
fn emit<S: 'static>(s: &mut S, tx: &mut Tx, change: Option<&Press>, next: f64, current: f64) {
    if (next - current).abs() > f64::EPSILON
        && let Some(press) = change
    {
        press.run(s, tx, vec![("value", Data::Number(next))]);
    }
}

/// `value` clamped to `min`..`max` and snapped to a whole `step` from `min`.
fn snapped(value: f64, min: f64, max: f64, step: f64) -> f64 {
    if !value.is_finite() {
        return min;
    }
    let steps = ((value - min) / step).round();
    (min + steps * step).clamp(min, max)
}

/// `value` as the readout prints it: `format`'s `{v}`, its printf conversion, or nothing at all,
/// in tabular figures with a true minus sign and thousands grouped.
fn readout(value: f64, step: f64, format: &str) -> String {
    let digits = decimals(step);
    let body = grouped(value, digits);
    if format.contains("{v}") {
        return format.replace("{v}", &body);
    }
    // `%d`, `%f`, `%.2f`, each optionally followed by a suffix (`%d°`). Split on chars, not bytes:
    // a suffix like `°` is two bytes.
    if let Some(spec) = format.strip_prefix('%') {
        let at = spec.find(|c: char| c != '.' && !c.is_ascii_digit()).unwrap_or(spec.len());
        let (flags, rest) = spec.split_at(at);
        if !rest.starts_with(['d', 'f']) {
            return body;
        }
        let places = flags.strip_prefix('.').and_then(|n| n.parse::<usize>().ok());
        let number = if rest.starts_with('d') { grouped(value.round(), 0) } else { grouped(value, places.unwrap_or(digits)) };
        return format!("{number}{}", &rest[1..]);
    }
    if format.is_empty() { body } else { format!("{body} {format}") }
}

/// `value` with `decimals` places, its integer part grouped by thousands.
fn grouped(value: f64, decimals: usize) -> String {
    let text = format!("{:.*}", decimals, value);
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => ("\u{2212}", rest),
        None => ("", text.as_str()),
    };
    let (whole, fraction) = match rest.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(text.len() + 4);
    out.push_str(sign);
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

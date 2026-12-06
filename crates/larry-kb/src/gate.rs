//! Whether one formula is fit to show a learner: the gate every LaTeX span passes before it replaces
//! the extractor's text.
//!
//! It is a pure predicate over the span, in its own module for two reasons: `larry-mcp` reports the same
//! verdicts a tool result (`formulas_in_chunks_bad` must stay 0), and the rules are the failure modes
//! measured on a real textbook (docs/larry/research/KNOWLEDGE_BASE.md §4.2), not guesses. Each one
//! names the shape it refuses, because the reason is what the report tallies.

/// Delimiter and operator pieces that must never survive into a `$…$` span: their presence means
/// pdf-inspector could not assemble the construct (a big delimiter, a brace-built group).
const DELIMITER_RESIDUE: [char; 12] = [
    '⎛', '⎝', '⎞', '⎠', '⎨', '⎩', '⎧', '⎫', '⎡', '⎣', '⎤', '⎦',
];

/// Whether a LaTeX string is fit to show a learner. `Err` is the reason it is not.
///
/// Pure, so the same predicate can gate a span from any extractor. The checks are the failure modes
/// measured on a real textbook:
/// * a delimiter piece that was never assembled (`⎛⎝`) or a stray `$`;
/// * unbalanced braces, parentheses or brackets — a half-open `\frac{` or `\lim_+(x-1`;
/// * a script with nothing to attach to (`_x\lim…`, `^{⎧⎨}`);
/// * run-together prose: eighteen or more letters with no gap;
/// * three or more four-letter words outside a command (`\mathbf{Figure}`, `thatiswhy`);
/// * a span that grew far beyond the text it replaces;
/// * an empty span, which is never worth a `$…$`.
pub fn quality(latex: &str, raw: &str) -> std::result::Result<(), &'static str> {
    let text = latex.trim();
    if text.is_empty() {
        return Err("empty");
    }
    if text.contains('$') {
        return Err("stray dollar");
    }
    if text.chars().any(|ch| DELIMITER_RESIDUE.contains(&ch)) {
        return Err("delimiter residue");
    }
    let mut depth = 0i32;
    for ch in text.chars() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return Err("unbalanced braces");
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err("unbalanced braces");
    }
    // Parentheses and brackets must close, and a script needs something to attach to: a half-open
    // `\lim_+(x-1` reads as corruption to a learner even though every brace is balanced, and
    // pdf-inspector produces it the same way as a stray `⎛` (a region that ends mid-formula).
    let (mut parens, mut brackets) = (0i32, 0i32);
    for ch in text.chars() {
        match ch {
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens < 0 {
                    return Err("unbalanced parentheses");
                }
            }
            '[' => brackets += 1,
            ']' => {
                brackets -= 1;
                if brackets < 0 {
                    return Err("unbalanced brackets");
                }
            }
            _ => {}
        }
    }
    if parens != 0 {
        return Err("unbalanced parentheses");
    }
    if brackets != 0 {
        return Err("unbalanced brackets");
    }
    let glyphs: Vec<char> = text.chars().collect();
    if matches!(glyphs.first(), Some('^' | '_')) {
        return Err("a script with nothing to attach to");
    }
    for (index, ch) in glyphs.iter().enumerate() {
        if matches!(ch, '^' | '_')
            && glyphs.get(index + 1).is_none_or(|next| next.is_whitespace())
        {
            return Err("a script with nothing to attach to");
        }
    }

    // A run of eighteen or more letters with no space is not a formula and not a word: it is prose
    // whose gaps the extractor lost (`Wecanfindaformulafor(g\circ f)(x)intwodifferentways`). Shown in
    // `$…$`, that reads worse than the plain sentence it came from, so it falls back to the text.
    let mut run = 0usize;
    let mut previous = ' ';
    for ch in text.chars() {
        if ch.is_ascii_alphabetic() && previous != '\\' {
            run += 1;
            if run >= 18 {
                return Err("run-together prose");
            }
        } else if !ch.is_ascii_alphabetic() {
            run = 0;
        }
        previous = ch;
    }

    // Words, not commands. A formula does not spell English, and three runs of four or more letters
    // outside a `\command` mean the region swallowed a sentence: `Therefore,_x\lim_{\rightarrow3}f(x)
    // doesnotexist.` is the shape that survives every check above. `\mathbf{Figure}` counts as a word
    // too, which is what we want — an extractor that bolds a caption into a formula is noise here.
    let mut words = 0usize;
    let mut run = 0usize;
    let mut command = false;
    for ch in text.chars().chain(std::iter::once(' ')) {
        if command {
            if ch.is_ascii_alphabetic() {
                continue;
            }
            command = false;
        }
        match ch {
            '\\' => {
                if run >= 4 {
                    words += 1;
                }
                run = 0;
                command = true;
            }
            ch if ch.is_ascii_alphabetic() => run += 1,
            _ => {
                if run >= 4 {
                    words += 1;
                }
                run = 0;
            }
        }
    }
    if words >= 3 {
        return Err("words inside a formula");
    }

    let span_chars = text.chars().filter(|ch| ch.is_alphanumeric()).count();
    let raw_chars = raw.chars().filter(|ch| ch.is_alphanumeric()).count();
    if span_chars < 1 && text.chars().count() < 2 {
        return Err("nothing to show");
    }
    if raw_chars > 0 && span_chars > raw_chars * 3 + 12 {
        return Err("longer than the text it replaces");
    }
    Ok(())
}

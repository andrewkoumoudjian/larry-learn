// The new-session mark: a hand-drawn cat with big ears reading an open book, laid out the way a pixel
// artist would on a 27 x 24 field and drawn by the app as filled squares of one ink, so it is crisp at
// any size, in the theme's ink, and decodes no image. The new-session page and the Library home both
// put it at the top of their column.
//
//   node scripts/brand/mark.mjs            # rewrite crates/opencode-ui/src/larry_mark.rs
//   node scripts/brand/mark.mjs --preview  # also write target/larry-shots/mark-vs-icon.png
//   node scripts/brand/mark.mjs --dump     # print the grid and the shade histogram, write nothing
//
// PNGs go through pngjs, installed outside the repo tree:
//   npm install --prefix target/brand pngjs
//
// Node 18+, no Python.
//
// Why the table is hand-drawn. The icon (apps/desktop/assets/icon/art-512.png) is a smooth-shaded
// render, not flat pixel art: the autocorrelation of its edge profiles has no period, the stair-steps
// of its silhouette run from 3 to 50 source pixels, and a block-average reconstruction error rises
// monotonically with block size, so no block size and no phase is "the art's own grid". Downsampling
// it automatically at the mark's 25 cells therefore gives a smudged figure with ragged edges — the
// earlier automatic reads did. So the mark is drawn by hand, cell by cell, from the icon as a
// reference, and this script only turns that grid into Rust.
//
// The design, on a 27 x 24 field with its axis at column 13 (the grid is trimmed to its box when it is
// emitted, which is columns 2 to 24 here):
//
//   fur       level 1, the darkest ink, everywhere on the cat
//   lit rim   level 2, one cell down the cat's left side and the left ear's outer edge, never on top
//   cover     level 3, the book's cover band, two cells thick and squared off at both ends
//   paper cut level 4, the page edges beside the gutter, and the eyes
//   pages     level 5, the two page blocks either side of a one-cell gutter
//
//   eyes      a three-cell slit each (paper cut, pupil, paper cut), centred four cells either side of
//             the axis, with a one-cell muzzle highlight two rows below
//   muzzle    level 3, one cell on the axis
//
// Every edge run of the silhouette is two cells or more except the ear tips, so no outline wobbles.

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const SOURCE = "apps/desktop/assets/icon/art-512.png";
const OUT = "crates/opencode-ui/src/larry_mark.rs";
const SHOTS = "target/larry-shots";

/// The mark, top to bottom: ' ' empty, '1' the darkest fur, '2' the fur's lit rim (and the book's
/// gutter), '3' the muzzle and the book's cover, '4' the page cuts and the eyes, '5' the pages.
///
/// Drawn by hand from the icon, with the head's axis on column 13. Column 0 and 1 and the last two
/// are empty on every row except the cover's, and the emitter trims the grid to its box.
const GRID = [
  "      1             1      ", // ear tips
  "      21           11      ",
  "      211         111      ",
  "      2111       1111      ",
  "      21111     11111      ",
  "      21111 111 11111      ", // ear bases, and the dip of the head between them
  "      211111111111111      ",
  "     21111111111111111     ", // the head at its widest
  "     21111111111111111     ",
  "     21111111111111111     ",
  "     21144111111144111     ",
  "     21111111111111111     ",
  "     21111111311111111     ",
  "      211111111111111      ", // eyes: a two-cell slit each
  "       2111111111111       ",
  "       2111111111111       ", // the muzzle
  "      211111111111111      ", // the jaw
  "   555111111111111111555   ", // the neck
  "  11155511111111111555111  ", // the chest, and the pages' outer top corners
  "  45555555555255555555554  ", // the paws on the pages, the pages opening
  "  55555555555255555555555  ", // the page cuts beside the gutter
  "  55555555555255555555555  ",
  "  44444444444244444444444  ",
  " 3333333333333333333333333 ", // the pages' bottom edge
  " 3333333333333333333333333 ", // the cover, squared off
];

/// Tonal steps of the one ink, darkest first.
const LEVELS = 5;
/// The ink's strength per level, as a share of the wordmark's stem. The order turns over with the
/// appearance: ink is lighter than a dark panel, so there the fur takes the least of it and the pages
/// the most; on a light panel ink is darker, so the fur takes the most. Either way the mark is a dark
/// cat on light pages, and all five steps stay apart. Mirrored in the Rust, `larry_mark::{DARK, LIGHT}`.
const DARK = [0.26, 0.34, 0.44, 0.58, 0.74];
const LIGHT = [0.88, 0.72, 0.55, 0.38, 0.3];

const args = new Set(process.argv.slice(2));

// --- the grid, checked and trimmed ---------------------------------------------------------------

const width = Math.max(...GRID.map((row) => row.length));
const ragged = GRID.filter((row) => row.length !== width);
if (ragged.length) throw new Error(`every row must be ${width} cells wide; ${ragged.length} are not`);
if (GRID.some((row) => /[^ 1-5]/.test(row))) throw new Error("cells are ' ' and '1' to '5' only");

let [top, bottom, left, right] = [GRID.length, -1, width, -1];
GRID.forEach((row, y) =>
  [...row].forEach((cell, x) => {
    if (cell === " ") return;
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
    left = Math.min(left, x);
    right = Math.max(right, x);
  }),
);
if (bottom < 0) throw new Error("the grid is empty");
const lines = GRID.slice(top, bottom + 1).map((row) => row.slice(left, right + 1).trimEnd());
const markW = right - left + 1;
const markH = bottom - top + 1;

const hist = Array.from({ length: LEVELS + 1 }, () => 0);
for (const line of lines) for (const ch of line) if (ch !== " ") hist[Number(ch)]++;

if (args.has("--dump")) {
  console.log(`${width} x ${GRID.length} drawn, ${markW} x ${markH} after trimming to ${left},${top}`);
  console.log(`levels 1..${LEVELS}: ${hist.slice(1).join(" ")} of ${hist.slice(1).reduce((a, b) => a + b, 0)} cells`);
  console.log(lines.map((l, i) => `${String(i).padStart(2)} ${l}`).join("\n"));
  process.exit(0);
}

// --- emit the Rust table -------------------------------------------------------------------------

const rust = `//! Larry's mark: a cat with big ears reading an open book, drawn as filled squares of one ink, so it
//! is crisp at any size, sits in the theme's ink and decodes no image. The new-session page and the
//! Library home both put it at the top of their column.
//!
//! Generated by \`scripts/brand/mark.mjs\` from the hand-drawn grid it holds:
//! ${markW} x ${markH} cells, ' ' empty, '1' the darkest fur, '2' the fur's lit rim and the book's
//! gutter, '3' the muzzle and the cover, '4' the page cuts and the eyes, '5' the pages. The table is
//! drawn by hand, not sampled: the icon (apps/desktop/assets/icon/art-512.png) is a shaded render
//! with no lattice of its own, and reading it automatically at this size gives a smudge. The icon is
//! the reference; the grid is the drawing.
//!
//! Regenerate with \`npm install --prefix target/brand pngjs && node scripts/brand/mark.mjs\`.

use rune::{Color, Direction, El, el, row};

use crate::palette::Pal;

/// The mark's width in cells: one character per cell in [\`MARK\`].
pub const MARK_W: usize = ${markW};
/// The mark's height in cells: one row per line of [\`MARK\`].
pub const MARK_H: usize = ${markH};

/// The ink's strength per level, as a share of the wordmark's stem: [\`MARK\`]'s '1' the cat's darkest
/// fur through to '${LEVELS}' its pages.
///
/// The order turns over with the appearance, because the ink is one colour and the panel is not: ink
/// is lighter than a dark panel, so there the fur takes the least of it (it comes out darkest) and
/// the pages the most; on a light panel ink is darker, so the fur takes the most. Either way the mark
/// is a dark cat on light pages, and all five steps stay apart.
const DARK: [f32; ${LEVELS}] = [${DARK.map((v) => v.toFixed(2)).join(", ")}];
const LIGHT: [f32; ${LEVELS}] = [${LIGHT.map((v) => v.toFixed(2)).join(", ")}];

/// The mark, top to bottom: ' ' is empty, '1' the darkest fur and '${LEVELS}' the pages.
pub const MARK: [&str; MARK_H] = [
${lines.map((l) => `    "${l}",`).join("\n")}
];

/// Larry's mark at a panel \`width\`: the cat reading a book, one ink and ${LEVELS} steps of it.
///
/// It takes the wordmark's place and height — the box upstream draws OpenCode's block logo in
/// (\`egg::view::rest_geo\`: 80% of up to 720 pt at the logo's 234:42, as the wordmark's font size) —
/// and its ink: the wordmark's stem (\`features/egg/src/view.rs::letter_colors\`), stepped by level.
///
/// A cell is a whole number of points and lands on whole-point multiples of itself, so every rect
/// starts and ends on the same device pixel grid and the mark stays crisp at any scale (Rune snaps
/// fills to whole device pixels by default: \`el/pixel_snap.rs\`). Horizontally adjacent cells of one
/// level are one rect, so a row costs a handful of elements, not one per cell.
pub fn mark(p: &Pal, width: f32) -> El {
    let cell = cell_size(width);
    let ink = stem(p);
    let tones = if p.dark { DARK } else { LIGHT };
    let mut grid = el().size(MARK_W as f32 * cell, MARK_H as f32 * cell).dir(Direction::Ltr);
    for (y, row_cells) in MARK.iter().enumerate() {
        // Rows are right-trimmed, so an editor that strips trailing spaces can't break the mark.
        let cells = row_cells.as_bytes();
        let mut x = 0;
        while x < cells.len() {
            let tone = cells[x];
            if tone == b' ' {
                x += 1;
                continue;
            }
            let start = x;
            while x < cells.len() && cells[x] == tone {
                x += 1;
            }
            let run = (x - start) as f32;
            let level = usize::from(tone - b'0');
            let color = ink.alpha(ink.a * tones[level - 1]);
            grid = grid.child(
                el().absolute(start as f32 * cell, y as f32 * cell)
                    .size(run * cell, cell)
                    .fill(color),
            );
        }
    }
    row().key("wordmark-row").w_full().justify_center().child(grid.key("wordmark"))
}

/// One cell's side in points: the wordmark's height (\`egg::view::rest_geo\`'s box, as the new-session
/// page sized its text) over the mark's rows, rounded to whole points so the squares stay crisp.
fn cell_size(width: f32) -> f32 {
    let width = if width > 0.0 { width } else { 1280.0 };
    let span = 0.8 * (width - 48.0).min(720.0);
    let height = (span * 42.0 / 234.0).clamp(16.0, 160.0);
    (height / MARK_H as f32).round().max(1.0)
}

/// The mark's ink: the flat wordmark's stem (\`features/egg/src/view.rs::letter_colors\`: Desktop's v1
/// \`--icon-base\`, \`wordmark.css:44-46\`; a chosen theme's nearest token).
fn stem(p: &Pal) -> Color {
    let hex = |h: &str| rune::color::hex(h).unwrap_or(Color::BLACK);
    match (p.theme, p.dark) {
        (0, true) => hex("#7e7e7e"),
        (0, false) => hex("#8f8f8f"),
        (_, _) => p.standard.icon,
    }
}
`;

writeFileSync(join(root, OUT), rust);
console.log(`wrote ${OUT}: ${markW}x${markH} cells, levels ${hist.slice(1).join(" ")}`);

// --- the preview: the icon beside the drawing ----------------------------------------------------

if (!args.has("--preview")) process.exit(0);

let PNG;
try {
  ({ PNG } = await import(join(root, "target/brand/node_modules/pngjs/lib/png.js")));
} catch {
  console.error("pngjs is missing: npm install --prefix target/brand pngjs");
  process.exit(1);
}

/// Cells are shown at this many pixels each, so a cell is a square a person can see.
const ZOOM = 12;
const GAP = 20;
const w = markW * ZOOM * 2 + GAP * 3;
const h = markH * ZOOM * 2 + GAP * 3;

const icon = PNG.sync.read(readFileSync(join(root, SOURCE)));
const shot = new PNG({ width: w, height: h });
const put = (x, y, c) => {
  const i = (y * w + x) * 4;
  shot.data[i] = c[0];
  shot.data[i + 1] = c[1];
  shot.data[i + 2] = c[2];
  shot.data[i + 3] = 255;
};
const mix = (bg, ink, a) => bg.map((c, i) => Math.round(c * (1 - a) + ink[i] * a));
const rgb = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) put(x, y, [0x3a, 0x3a, 0x3a]);

/// The icon, cropped to its plate and box-averaged down to the mark's box, so the pair is the icon at
/// the mark's size beside the drawing at the mark's size.
const CROP = { x: 10, y: 8, w: 492, h: 488 };
const iconAt = (px, py) => {
  const x0 = CROP.x + (px / (markW * ZOOM)) * CROP.w;
  const y0 = CROP.y + (py / (markH * ZOOM)) * CROP.h;
  const x1 = x0 + CROP.w / (markW * ZOOM);
  const y1 = y0 + CROP.h / (markH * ZOOM);
  let [r, g, b, a, n] = [0, 0, 0, 0, 0];
  for (let sy = Math.floor(y0); sy < Math.max(Math.floor(y0) + 1, y1); sy++)
    for (let sx = Math.floor(x0); sx < Math.max(Math.floor(x0) + 1, x1); sx++) {
      if (sx < 0 || sy < 0 || sx >= icon.width || sy >= icon.height) continue;
      const i = (sy * icon.width + sx) * 4;
      const alpha = icon.data[i + 3] / 255;
      r += icon.data[i] * alpha;
      g += icon.data[i + 1] * alpha;
      b += icon.data[i + 2] * alpha;
      a += alpha;
      n++;
    }
  if (!n || !a) return [0x3a, 0x3a, 0x3a];
  return [r / a, g / a, b / a].map((c) => Math.round(c * (a / n) + 0x3a * (1 - a / n)));
};

const VIEWS = [
  { name: "dark", bg: "#161616", ink: "#7e7e7e", tones: DARK },
  { name: "light", bg: "#ffffff", ink: "#8f8f8f", tones: LIGHT },
];
VIEWS.forEach((view, band) => {
  const bg = rgb(view.bg);
  const ink = rgb(view.ink);
  const y0 = GAP + band * (markH * ZOOM + GAP * 3);
  // Left: the icon at the mark's size.
  for (let py = 0; py < markH * ZOOM; py++)
    for (let px = 0; px < markW * ZOOM; px++) put(GAP + px, y0 + py, iconAt(px, py));
  // Right: the drawing, one cell per character, in this appearance's ramp.
  const x0 = GAP * 2 + markW * ZOOM;
  for (let y = y0; y < y0 + markH * ZOOM; y++) for (let x = x0; x < x0 + markW * ZOOM; x++) put(x, y, bg);
  for (let cy = 0; cy < markH; cy++)
    for (let cx = 0; cx < markW; cx++) {
      const ch = lines[cy][cx] ?? " ";
      if (ch === " ") continue;
      const c = mix(bg, ink, view.tones[Number(ch) - 1]);
      for (let py = 0; py < ZOOM; py++) for (let px = 0; px < ZOOM; px++) put(x0 + cx * ZOOM + px, y0 + cy * ZOOM + py, c);
    }
});

mkdirSync(join(root, SHOTS), { recursive: true });
writeFileSync(join(root, SHOTS, "mark-vs-icon.png"), PNG.sync.write(shot));
console.log(`wrote ${SHOTS}/mark-vs-icon.png (${w}x${h}, left the icon, right the mark, dark then light)`);

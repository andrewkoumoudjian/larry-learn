// The new-session mark: the app icon (docs/larry/brand/larry-icon-source.png: a dark cat with big
// ears reading an open book on a light plate) reduced to a coarse grid of shade cells, which the app
// draws natively as filled squares, so the mark is crisp at any size, follows the theme's ink and
// decodes no image.
//
//   node scripts/brand/mark.mjs            # rewrite crates/opencode-ui/src/larry_mark.rs
//   node scripts/brand/mark.mjs --preview  # also render target/larry-shots/mark-flat-{dark,light}.png
//   node scripts/brand/mark.mjs --dump     # print the grid and the tone histogram, write nothing
//
// PNGs go through pngjs, installed outside the repo tree:
//   npm install --prefix target/brand pngjs
//
// Node 18+, no Python. The picture is three regions of one ink, not a blank luminance ramp: the cat's
// fur is the darkest tone, the book's brown cover and spine the mid tone, the open pages the lightest
// non-empty tone (with the spine's dark line between them). The plate, its border and the drop shadow
// are dropped; single-cell speckle is cleaned off both edges; the grid is trimmed to what's left.

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const SOURCE = "docs/larry/brand/larry-icon-source.png";
const OUT = "crates/opencode-ui/src/larry_mark.rs";
const SHOTS = "target/larry-shots";

let PNG;
try {
  ({ PNG } = await import(join(root, "target/brand/node_modules/pngjs/lib/png.js")));
} catch {
  console.error("pngjs is missing: npm install --prefix target/brand pngjs");
  process.exit(1);
}

/// The grid's width in cells. The icon reads at 32 px square, so 32 cells across the cat and the
/// book is the coarse grid a pixel mark wants: every edge is a deliberate step, not a jaggy rim.
const CELLS = 32;
/// A cell holding less of the cat or the book than this is empty.
const KEEP = 0.35;
/// Below this luminance a pixel is fur or a book edge, never a page.
const INK = 0.5;
/// Subject pieces smaller than this share of the largest are specks of the plate's shading.
const SPECK = 0.02;
/// How far past the book's brown cover its pages can reach: the page blocks stand a little proud of
/// the cover, and the box is drawn on the cover's own extent.
const BOOK = 30;
/// A hole in the cat bigger than this many pixels is the plate behind it, not part of the mark.
const HOLE = 20000;
/// The ink's strength per role, as a share of the wordmark's stem, in the order `MARK` names them:
/// cat body, lit fur, book cover, open pages. One ink, four steps, and the order turns over with the
/// appearance — ink is lighter than a dark panel but darker than a light one — so the cat comes out
/// darkest on both. Mirrored in the Rust, `larry_mark::{DARK, LIGHT}`.
const DARK = [0.2, 0.29, 0.37, 0.46];
const LIGHT = [0.95, 0.76, 0.58, 0.36];
/// A page-class blob smaller than this many cells is an eye or a highlight: it draws as a gap in the
/// cat, not as ink (the cat's eyes must read as holes, and the book's pages are far bigger).
const GAP = 3;
const args = new Set(process.argv.slice(2));

// --- read the source ---------------------------------------------------------------------------

const png = PNG.sync.read(readFileSync(join(root, SOURCE)));
const { width: W, height: H, data } = png;
const px = (x, y) => {
  const i = (y * W + x) * 4;
  return [data[i] / 255, data[i + 1] / 255, data[i + 2] / 255, data[i + 3] / 255];
};
const lum = (r, g, b) => 0.2126 * r + 0.7152 * g + 0.0722 * b;
const sat = (r, g, b) => {
  const max = Math.max(r, g, b);
  return max === 0 ? 0 : (max - Math.min(r, g, b)) / max;
};

// --- look for the art's own pixel lattice ------------------------------------------------------

/// A pixel-art source is runs of identical pixels: its cell is the run it repeats at. This one is a
/// smooth render, so the runs are a pixel or two and there is nothing to snap to; say so rather than
/// inventing a lattice, and lay the mark's own grid over it.
function lattice() {
  let same = 0;
  let pairs = 0;
  const runs = new Map();
  for (let y = 0; y < H; y++) {
    let run = 1;
    for (let x = 1; x < W; x++) {
      const i = (y * W + x) * 4;
      const j = (y * W + x - 1) * 4;
      const eq = data[i] === data[j] && data[i + 1] === data[j + 1] && data[i + 2] === data[j + 2] && data[i + 3] === data[j + 3];
      pairs++;
      if (eq) {
        same++;
        run++;
      } else {
        runs.set(run, (runs.get(run) ?? 0) + 1);
        run = 1;
      }
    }
  }
  const [mode, count] = [...runs.entries()].sort((a, b) => b[1] - a[1])[0];
  const share = count / [...runs.values()].reduce((a, b) => a + b, 0);
  return { mode, pixelArt: mode >= 4 && share > 0.5 };
}

const art = lattice();

// --- the subject: the cat and the book, without the plate or the shadow ------------------------

/// What each pixel is: the open book's pages (1), its brown cover and spine (2), or the cat (3).
const REGION = { page: 1, cover: 2, cat: 3 };
const ink = new Uint8Array(W * H);
const region = new Uint8Array(W * H);
for (let y = 0; y < H; y++) {
  for (let x = 0; x < W; x++) {
    const [r, g, b, a] = px(x, y);
    // A pixel the plate's shadow leaves half-transparent is never ink, whatever its colour.
    if (a < 0.9) continue;
    const l = lum(r, g, b);
    if (l >= INK) continue;
    ink[y * W + x] = 1;
    // The book's brown cover and its spine are far more saturated (0.6-0.7) than the fur's own
    // purple-grey (0.1-0.25): that one number separates the book from the cat.
    region[y * W + x] = sat(r, g, b) >= 0.45 && r > b ? REGION.cover : REGION.cat;
  }
}

/// Pieces of a mask, largest first.
function pieces(mask) {
  const seen = new Uint8Array(W * H);
  const out = [];
  for (let start = 0; start < W * H; start++) {
    if (!mask[start] || seen[start]) continue;
    const part = [];
    const queue = [start];
    seen[start] = 1;
    for (let qi = 0; qi < queue.length; qi++) {
      const i = queue[qi];
      part.push(i);
      const x = i % W;
      const y = (i - x) / W;
      for (const [nx, ny] of [
        [x - 1, y],
        [x + 1, y],
        [x, y - 1],
        [x, y + 1],
      ]) {
        if (nx < 0 || ny < 0 || nx >= W || ny >= H) continue;
        const j = ny * W + nx;
        if (mask[j] && !seen[j]) {
          seen[j] = 1;
          queue.push(j);
        }
      }
    }
    out.push(part);
  }
  return out.sort((a, b) => b.length - a.length);
}

/// Each pixel's distance to the nearest pixel the mask sets, by chamfer.
function distanceTo(mask) {
  const d = new Float64Array(W * H).fill(1e9);
  for (let i = 0; i < W * H; i++) if (mask[i]) d[i] = 0;
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const i = y * W + x;
      let v = d[i];
      if (x > 0) v = Math.min(v, d[i - 1] + 1);
      if (y > 0) v = Math.min(v, d[i - W] + 1);
      if (x > 0 && y > 0) v = Math.min(v, d[i - W - 1] + 1.41);
      if (x < W - 1 && y > 0) v = Math.min(v, d[i - W + 1] + 1.41);
      d[i] = v;
    }
  }
  for (let y = H - 1; y >= 0; y--) {
    for (let x = W - 1; x >= 0; x--) {
      const i = y * W + x;
      let v = d[i];
      if (x < W - 1) v = Math.min(v, d[i + 1] + 1);
      if (y < H - 1) v = Math.min(v, d[i + W] + 1);
      if (x < W - 1 && y < H - 1) v = Math.min(v, d[i + W + 1] + 1.41);
      if (x > 0 && y < H - 1) v = Math.min(v, d[i + W - 1] + 1.41);
      d[i] = v;
    }
  }
  return d;
}

/// What the outside reaches, never crossing the mask.
function outsideOf(mask) {
  const outside = new Uint8Array(W * H);
  const queue = [];
  const push = (x, y) => {
    if (x < 0 || y < 0 || x >= W || y >= H) return;
    const i = y * W + x;
    if (outside[i] || mask[i]) return;
    outside[i] = 1;
    queue.push(i);
  };
  for (let x = 0; x < W; x++) {
    push(x, 0);
    push(x, H - 1);
  }
  for (let y = 0; y < H; y++) {
    push(0, y);
    push(W - 1, y);
  }
  for (let qi = 0; qi < queue.length; qi++) {
    const i = queue[qi];
    const x = i % W;
    const y = (i - x) / W;
    push(x - 1, y);
    push(x + 1, y);
    push(x, y - 1);
    push(x, y + 1);
  }
  return outside;
}

/// The cat and the book. The plate's own rim leaves thin dark specks, so only pieces the size of the
/// cat survive. Its holes are the eyes and the book's pages: the eyes come back filled, and the pages
/// — which share the plate's colour and open onto it through the book's bright edge — come back from
/// the book's own box, the extent of its brown cover.
const body = new Uint8Array(W * H);
const found = pieces(ink);
for (const part of found) if (part.length >= found[0].length * SPECK) for (const i of part) body[i] = 1;

const filled = new Uint8Array(W * H);
const outside = outsideOf(body);
for (let i = 0; i < W * H; i++) filled[i] = outside[i] ? 0 : 1;

/// The book's box: the extent of its brown cover — the largest brown piece, so a warm pixel on the
/// plate's rim can't stretch the box over the whole icon — with the page blocks that stand proud of it.
const book = (() => {
  const cover = new Uint8Array(W * H);
  for (let i = 0; i < W * H; i++) cover[i] = body[i] && region[i] === REGION.cover ? 1 : 0;
  const largest = pieces(cover)[0];
  if (!largest) throw new Error("no cover found: the book's brown is gone");
  let [y0, y1] = [H, -1];
  for (const i of largest) {
    const y = Math.floor(i / W);
    y0 = Math.min(y0, y);
    y1 = Math.max(y1, y);
  }
  return { y0: y0 - BOOK, y1: y1 + BOOK };
})();

/// Each row the book spans, between its own left and right edges: that span is the inside of the book,
/// where the light pixels are the open pages and not the plate they share a colour with.
const bookRows = (() => {
  const out = new Int32Array(H * 2).fill(-1);
  for (let y = Math.max(0, book.y0); y <= Math.min(H - 1, book.y1); y++) {
    let [x0, x1] = [W, -1];
    for (let x = 0; x < W; x++)
      if (body[y * W + x]) {
        x0 = Math.min(x0, x);
        x1 = Math.max(x1, x);
      }
    if (x1 >= 0) {
      out[y * 2] = x0;
      out[y * 2 + 1] = x1;
    }
  }
  return out;
})();

/// The cat's holes that are its own: the eyes, and the shadow under a paw. The plate's rim is a closed
/// dark curve too, and the hole it makes is the whole plate — that one is not the mark.
const holes = new Uint8Array(W * H);
for (const part of pieces(filled.map((v, i) => (v && !body[i] ? 1 : 0)))) {
  if (part.length > HOLE) continue;
  for (const i of part) holes[i] = 1;
}

const subject = new Uint8Array(W * H);
for (let y = 0; y < H; y++) {
  const [x0, x1] = [bookRows[y * 2], bookRows[y * 2 + 1]];
  for (let x = 0; x < W; x++) {
    const i = y * W + x;
    const inBook = x1 >= 0 && x > x0 && x < x1;
    // Inside the book the light pixels are its pages; elsewhere only the ink and its own holes are.
    subject[i] = holes[i] || (inBook && !ink[i] && lum(...px(x, y).slice(0, 3)) >= INK) ? 1 : 0;
  }
}
for (let i = 0; i < W * H; i++) if (body[i]) subject[i] = 1;

let [minX, minY, maxX, maxY] = [W, H, -1, -1];
for (let y = 0; y < H; y++)
  for (let x = 0; x < W; x++)
    if (subject[y * W + x]) {
      minX = Math.min(minX, x);
      minY = Math.min(minY, y);
      maxX = Math.max(maxX, x);
      maxY = Math.max(maxY, y);
    }
if (maxX < 0) throw new Error("nothing kept: the plate filter ate the cat");

// --- sample the cells --------------------------------------------------------------------------

const span = { w: maxX - minX + 1, h: maxY - minY + 1 };
const cols = CELLS;
const rows = Math.round((span.h / span.w) * CELLS);
const cells = [];
for (let cy = 0; cy < rows; cy++) {
  const line = [];
  for (let cx = 0; cx < cols; cx++) {
    const x0 = minX + (cx * span.w) / cols;
    const x1 = minX + ((cx + 1) * span.w) / cols;
    const y0 = minY + (cy * span.h) / rows;
    const y1 = minY + ((cy + 1) * span.h) / rows;
    let total = 0;
    let count = 0;
    let sum = 0;
    const byRegion = [0, 0, 0, 0];
    for (let y = Math.floor(y0); y < Math.ceil(y1); y++) {
      for (let x = Math.floor(x0); x < Math.ceil(x1); x++) {
        // Weight each pixel by how much of the cell it covers: cells are not whole pixels.
        const w = (Math.min(x + 1, x1) - Math.max(x, x0)) * (Math.min(y + 1, y1) - Math.max(y, y0));
        if (w <= 0) continue;
        total += w;
        const i = y * W + x;
        if (!subject[i]) continue;
        count += w;
        sum += w * lum(...px(x, y).slice(0, 3));
        byRegion[region[i] || REGION.page] += w;
      }
    }
    const share = total ? count / total : 0;
    if (share < KEEP) {
      line.push(null);
      continue;
    }
    // A cell belongs to the region most of it is: white pages, the brown cover, or the cat.
    let best = REGION.cat;
    for (const r of [REGION.page, REGION.cover]) if (byRegion[r] > byRegion[best]) best = r;
    line.push({ share, lum: count ? sum / count : 1, region: best });
  }
  cells.push(line);
}

// --- tones: the cat two steps of dark, the cover mid, the pages light --------------------------

/// The cat's fur spans dark-to-mid, so its cells split at their own median: the body keeps the
/// darkest tone and the fur that catches the light steps up one.
const catCut = (() => {
  const cat = [];
  for (const line of cells) for (const c of line) if (c && c.region === REGION.cat) cat.push(c.lum);
  cat.sort((a, b) => a - b);
  return cat.length ? cat[Math.floor(cat.length * 0.6)] : 0.1;
})();

/// The eyes and a highlight or two are page-class but too small to be pages: they draw as gaps in
/// the cat, so the face reads as a face.
const gaps = (() => {
  const out = new Set();
  const seen = new Set();
  for (let y = 0; y < rows; y++) {
    for (let x = 0; x < cols; x++) {
      const cell = cells[y][x];
      if (!cell || cell.region !== REGION.page || seen.has(`${x},${y}`)) continue;
      const part = [];
      const queue = [[x, y]];
      seen.add(`${x},${y}`);
      for (let qi = 0; qi < queue.length; qi++) {
        const [qx, qy] = queue[qi];
        part.push([qx, qy]);
        for (let dy = -1; dy <= 1; dy++) {
          for (let dx = -1; dx <= 1; dx++) {
            const nx = qx + dx;
            const ny = qy + dy;
            if (nx < 0 || ny < 0 || nx >= cols || ny >= rows) continue;
            const key = `${nx},${ny}`;
            const next = cells[ny][nx];
            if (!next || next.region !== REGION.page || seen.has(key)) continue;
            seen.add(key);
            queue.push([nx, ny]);
          }
        }
      }
      if (part.length < GAP) for (const [px2, py2] of part) out.add(`${px2},${py2}`);
    }
  }
  return out;
})();

/// Each cell's role, the letter the table carries: 'c' the cat's body, 'f' its lit fur, 'b' the
/// book's cover and spine, 'p' its open pages. The app turns a role into ink, per appearance.
const tone = (cell, x, y) => {
  if (!cell || gaps.has(`${x},${y}`)) return "";
  if (cell.region === REGION.page) return "p";
  if (cell.region === REGION.cover) return "b";
  return cell.lum > catCut ? "f" : "c";
};

/// Clean the grid's speckle so every edge looks deliberate: a lone cell with fewer than two
/// neighbours goes, and a hole of one cell inside the body fills. Twice, so a change can't leave a
/// new lone cell behind.
let grid = cells.map((line, y) => line.map((cell, x) => tone(cell, x, y)));
const around = (x, y) => {
  let n = 0;
  for (let dy = -1; dy <= 1; dy++)
    for (let dx = -1; dx <= 1; dx++) {
      if (!dx && !dy) continue;
      const nx = x + dx;
      const ny = y + dy;
      if (nx < 0 || ny < 0 || nx >= cols || ny >= rows) continue;
      if (grid[ny][nx]) n++;
    }
  return n;
};
for (let pass = 0; pass < 2; pass++) {
  grid = grid.map((line, y) => line.map((cell, x) => (cell && around(x, y) < 2 ? 0 : cell)));
  grid = grid.map((line, y) => line.map((cell, x) => (!cell && around(x, y) >= 7 ? "b" : cell)));
}

const lines = grid.map((line) => line.map((cell) => cell || " ").join("").trimEnd());
while (lines[0] && lines[0].trim() === "") {
  lines.shift();
  grid.shift();
}
while (lines.length && lines[lines.length - 1].trim() === "") {
  lines.pop();
  grid.pop();
}
// Trim the left edge: the first cell of every row that still has ink.
let first = Infinity;
for (const line of lines) {
  const at = line.search(/[^ ]/);
  if (at >= 0) first = Math.min(first, at);
}
if (first === Infinity) throw new Error("nothing kept: every cell came out empty");
for (let y = 0; y < lines.length; y++) lines[y] = lines[y].slice(first);

const markW = Math.max(...lines.map((line) => line.length));
const markH = lines.length;

const hist = { c: 0, f: 0, b: 0, p: 0 };
for (const line of lines) for (const ch of line) if (ch !== " ") hist[ch]++;

if (args.has("--dump")) {
  console.log(`source ${W}x${H}: ${art.pixelArt ? `${art.mode}px cells` : `no pixel lattice (runs of ${art.mode}px)`}`);
  console.log(`subject ${span.w}x${span.h} px at ${minX},${minY}; ${markW}x${markH} cells of ${(span.w / cols).toFixed(1)} px; cat cut ${catCut.toFixed(3)}`);
  console.log(lines.join("\n"));
  console.log(`roles cat ${hist.c} fur ${hist.f} book ${hist.b} pages ${hist.p} | gaps ${gaps.size} | blank ${markW * markH - (hist.c + hist.f + hist.b + hist.p)}`);
  process.exit(0);
}

// --- emit the Rust table -----------------------------------------------------------------------

const rust = `//! Larry's mark: the app icon (a cat with big ears reading an open book) as a coarse grid of cells,
//! drawn as filled squares so it is crisp at any size, sits in the theme's own ink and decodes no
//! image. The new-session page and the Library home both put it at the top of their column.
//!
//! Generated by \`scripts/brand/mark.mjs\` from \`docs/larry/brand/larry-icon-source.png\`
//! (${W}x${H}). That art is a smooth render rather than pixel art (its runs are ${art.mode}px), so the
//! generator lays its own grid over the cat and the book: ${markW} x ${markH} cells of ${(span.w / cols).toFixed(1)} source
//! pixels, the size the icon reads at. It drops the plate, its border and the drop shadow, segments
//! what is left into the cat's fur, the book's brown cover and spine and its near-white pages, splits
//! the fur at its own median so the body and the lit fur are two steps, draws the eyes as gaps and
//! cleans single-cell speckle. ' ' is empty; 'c', 'f', 'b' and 'p' are the roles below.
//!
//! Regenerate with \`npm install --prefix target/brand pngjs && node scripts/brand/mark.mjs\`.

use rune::{Color, Direction, El, el, row};

use crate::palette::Pal;

/// The mark's width in cells: one character per cell in [\`MARK\`].
pub const MARK_W: usize = ${markW};
/// The mark's height in cells: one row per line of [\`MARK\`].
pub const MARK_H: usize = ${markH};

/// The ink's strength per role, as a share of the wordmark's stem: [\`MARK\`]'s 'c' the cat's body,
/// 'f' its lit fur, 'b' the book's cover and spine, 'p' its open pages.
///
/// The order turns over with the appearance, because the ink is one colour and the panel is not: ink
/// is lighter than a dark panel, so there the cat takes the least ink (it comes out darkest) and the
/// pages the most (brightest); on a light panel ink is darker, so the cat takes the most. Either way
/// the mark is a dark cat on light pages, and the four steps stay apart (the wordmark's own 16% would
/// flatten a figure this small into one smudge).
const DARK: [f32; 4] = [${DARK.map((v) => v.toFixed(2)).join(", ")}];
const LIGHT: [f32; 4] = [${LIGHT.map((v) => v.toFixed(2)).join(", ")}];

/// The mark, top to bottom: ' ' is empty, and the cat ('c', 'f') reads over the book ('b', 'p').
pub const MARK: [&str; MARK_H] = [
${lines.map((l) => `    "${l}",`).join("\n")}
];

/// Larry's mark at a panel \`width\`: the cat reading a book, one ink and four steps.
///
/// It takes the wordmark's place and height — the box upstream draws OpenCode's block logo in
/// (\`egg::view::rest_geo\`: 80% of up to 720 pt at the logo's 234:42, as the wordmark's font size) —
/// and its ink: the wordmark's stem (\`features/egg/src/view.rs::letter_colors\`), stepped by role.
///
/// A cell is a whole number of points and lands on whole-point multiples of itself, so every rect
/// starts and ends on the same device pixel grid and the mark stays crisp at any scale (Rune snaps
/// fills to whole device pixels by default: \`el/pixel_snap.rs\`). Horizontally adjacent cells of one
/// role are one rect, so a row costs a handful of elements, not one per cell.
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
            let role = cells[x];
            if role == b' ' {
                x += 1;
                continue;
            }
            let start = x;
            while x < cells.len() && cells[x] == role {
                x += 1;
            }
            let run = (x - start) as f32;
            let color = ink.alpha(ink.a * tones[role_of(role)]);
            grid = grid.child(
                el().absolute(start as f32 * cell, y as f32 * cell)
                    .size(run * cell, cell)
                    .fill(color),
            );
        }
    }
    row().key("wordmark-row").w_full().justify_center().child(grid.key("wordmark"))
}

/// A [\`MARK\`] cell's index into [\`DARK\`] and [\`LIGHT\`].
fn role_of(cell: u8) -> usize {
    match cell {
        b'c' => 0,
        b'f' => 1,
        b'b' => 2,
        _ => 3,
    }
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
console.log(`wrote ${OUT}: ${markW}x${markH} cells, roles cat ${hist.c} fur ${hist.f} book ${hist.b} pages ${hist.p}`);

// --- a flat render at 10x, for reading the grid before the app builds ---------------------------

if (!args.has("--preview")) process.exit(0);

/// The roles, in the order DARK and LIGHT hold their tones.
const ROLES = ["c", "f", "b", "p"];
const VIEWS = [
  { name: "dark", bg: "#161616", ink: "#7e7e7e", tones: DARK },
  { name: "light", bg: "#ffffff", ink: "#8f8f8f", tones: LIGHT },
];
const rgb = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
const SCALE = 10;
const cellPt = Math.max(1, Math.round(Math.min(160, Math.max(16, (0.8 * Math.min(1280 - 48, 720) * 42) / 234)) / markH));
const w = markW * cellPt * SCALE + 40 * 2;
const h = markH * cellPt * SCALE + 40 * 2;
mkdirSync(join(root, SHOTS), { recursive: true });
for (const view of VIEWS) {
  const out = new PNG({ width: w, height: h });
  const bg = rgb(view.bg);
  const ink = rgb(view.ink);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const cx = Math.floor((x - 40) / (cellPt * SCALE));
      const cy = Math.floor((y - 40) / (cellPt * SCALE));
      const ch = x >= 40 && y >= 40 && cx < markW && cy < markH ? (lines[cy][cx] ?? " ") : " ";
      const a = ch === " " ? 0 : view.tones[ROLES.indexOf(ch)];
      const i = (y * w + x) * 4;
      for (let c = 0; c < 3; c++) out.data[i + c] = Math.round(bg[c] * (1 - a) + ink[c] * a);
      out.data[i + 3] = 255;
    }
  }
  writeFileSync(join(root, SHOTS, `mark-flat-${view.name}.png`), PNG.sync.write(out));
  console.log(`wrote ${SHOTS}/mark-flat-${view.name}.png (${w}x${h})`);
}

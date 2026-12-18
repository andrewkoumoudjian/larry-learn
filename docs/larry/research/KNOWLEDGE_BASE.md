# Knowledge base spike (worker R2) — a per-subject textbook index in Rust

> **Since this was written:** pages, figure crops, page text and outlines are drawn and read by
> Darkline's engine (`reader-core`, `crates/larry-kb/src/render.rs`), linked into the app. PDFium,
> `firecrawl-pdfium`, its download and `PDFIUM_LIB_PATH` are gone; where this note says PDFium below,
> it records what the spike measured.

Status: phase 2. `crates/larry-kb` is the library, and it is **wired into the tutor**:
`learn_source_search` and `learn_source_ingest` in `larry-mcp`, plus `KbProvider` for code mode. Not yet
wired into the desktop app's screens (the Library UI has no sources page).
Read with [PLAN.md](../PLAN.md) §3 (`sources/`) and §5.

## 0. Recommendation

1. **Extractor: `pdf-inspector` 1.27 (MIT, pure Rust, no native deps).** One load gives per-page Markdown
   with `#`–`#####` headings, tables, captions, bold/italic, page breaks, plus position-aware `TextItem`s
   (font, size, bold, colour, page); per-page text/scanned routing; and **LaTeX for born-digital math
   regions** (`math` module, undocumented in its README). Keep `pdfium` (runtime `.so`, downloaded on
   demand) only for crops: figures, formula fallbacks, OCR pages.
2. **Formulas are the one thing Markdown destroys, and the gate is mandatory.**
   Its Markdown is glyph soup (`sin ⎛⎝ x 3⎞⎠`, fraction bars as `<u>` spans); its
   `extract_math_latex_in_regions_mem` produces correct LaTeX for *isolated* formula runs
   (`$y=f(a)+f'(a)(x-a).$`, `$dy=(2x+2)dx.$`) but mangles prose-interleaved
   inline math: **29 % of spans carried stray delimiters or unbalanced braces** before the gate, and a
   region that starts mid-formula produces fragments like `$n_⎝^⎛$`. The gate is now implemented
   (§4.2): seven refusal families, a pure predicate, and the audit over the stored chunks reports
   **0 of 2,547 spans suspicious**, down from 3,120 of 10,688. Coverage is the price: 2,906 of 12,948
   regions survive as LaTeX. The crops are also what a scanned book needs, and the `MathGate`
   (`invisible`/`unmapped`/`non_math_fonts`) is what routes those pages.
3. **Chunk structure-first** (section-bounded, 300–800 tokens, ≤2 overlap blocks), id = BLAKE3 over
   content + locator, locator = `{source, page range, section path}`.
4. **Retrieval: SQLite FTS5 (BM25) + `model2vec` static vectors in the same file, fused with RRF.**
   `potion-base-8M` is 28 MiB, 256-d, MIT, no ONNX runtime, no GPU; brute-force cosine over ~6 k chunks.
5. **Alignment is two-stage**: embeddings propose anchors, the `source-indexer` agent confirms them into
   `sources/anchors.json`. Textbook exercises with the book's own answer become the practice bank.
6. **Distribution**: PDFium (7.3 MiB `libpdfium.so`, pinned sha256) and, later, ONNX Runtime for OCR and
   formula recognition are on-demand downloads into the app data dir — never linked, never bundled.

Measured on OpenStax *Calculus Volume 1* (875 pages, 42.5 MiB, text-based): **1,391 chunks, 2,906 formulas
as LaTeX with 0 malformed spans, 343 figure captions and 343 crops, 999 exercises (154 answered), a
3.8 MiB index, 205 s one-off ingest, 14–24 ms per hybrid query** on a contended 4-core box with no GPU,
`release-quick` profile; see §2.3, §4.2, §7.2 and §12.

## 1. What the user asked for

> "I want to put my textbook in the directory I'm working in. It's chunked and embedded, and each part
> is linked to the related curriculum component."

Concretely: a per-subject, local, lightweight knowledge base — ingest → structure → chunk → embed →
retrieve → align — that a tutor agent can search, open by locator, and cite.

## 2. Ingestion

### 2.1 Format order

PDF first (textbooks, lecture slides), then EPUB, Markdown, plain text, HTML. Only PDF is implemented
here: PDF is the only format whose *structure* (columns, captions, math, figures) must be recovered from
a rendering, and it is the hard case. EPUB/HTML/Markdown arrive with structure already (`<h1>`…, `#`),
so they reuse the same chunker and store: a front-end that yields `Vec<PageText>` +
`Vec<Heading>` is all they need. Text files are one page.

### 2.2 PDF extractor evaluation

| Crate | License | Build | What it gives | Verdict |
|---|---|---|---|---|
| **pdf-inspector 1.27.2** | MIT | pure Rust, ~40 s cold build | per-page Markdown (H1–H5, lists, tables, captions, bold/italic, page breaks), positioned `TextItem`s (font, size, bold, colour, rotation, page), PDF-type + per-page OCR routing, structure tree for tagged PDFs, **LaTeX for math regions**, region text/tables/tables-cells, PDFium renderer behind a feature | **chosen** |
| pdf-extract 0.12 | MIT | pure Rust | glyph callback (`output_character`) and naive per-page text; no columns, no Markdown, no tables, no math | kept only as the comparison baseline in `examples/extract_eval.rs` |
| pdf_oxide 0.3 | MIT | pure Rust, heavy deps (`taffy`, `image`, `office_oxide`) | text, layout claims, OCR hooks | not adopted: heavier tree, no math-to-LaTeX, no Markdown structure |
| lopdf 0.45 | MIT | pure Rust | objects only | **kept for one job**: `/Outlines` (bookmarks) and `/MediaBox`, which pdf-inspector does not expose |
| mupdf 0.8 | **AGPL-3.0** | vendored C/C++, multi-minute build, large sysroot | best-in-class rendering and text | license-compatible but a second C toolchain and a large binary; not needed |
| pdfium-render 0.9 | Apache-2.0/MIT wrapper of PDFium (BSD-3) | needs a runtime `libpdfium.so` | rendering only | superseded by `firecrawl-pdfium` (same pinned binary, simpler FFI) |

Two build facts worth knowing:
* pdf-inspector 1.27.2 **does not compile with `vision`/`render-pdfium` unless `ocr` is also on**
  (`vision/fusion.rs` imports `complete_table_markdown_from_items`, which is `#[cfg(feature = "ocr")]`).
  We use default features and render with `firecrawl-pdfium` 0.1 directly.
* The workspace sets `LIBSQLITE3_FLAGS` in `.cargo/config.toml`; `libsqlite3-sys` adds
  `-DSQLITE_ENABLE_FTS5` unconditionally in bundled mode, so `rusqlite` with `features = ["bundled"]`
  has FTS5 (and `bm25()`), while the rest of the footprint stays stripped.

### 2.3 Measured extraction (OpenStax *Calculus Volume 1*, CC BY 4.0)

Source: *Calculus Volume 1* (OpenStax, Strang & Herman), 875 pages, 46,637,858 bytes (44.5 MiB),
downloaded from the Internet Archive mirror (the `assets.openstax.org` origin returns 403 to this
host). Second file downloaded but not run: *University Physics Volume 1*, 68,746,766 bytes.

| Measurement | Value |
|---|---|
| pdf-inspector classification | `TextBased`, confidence 1.00, 0 CMap gaps |
| pages | 875 |
| pages routed to OCR (`needs_ocr`) | 5 — pages 2, 7, 505, 777, 801 (cover, part pages, plates) |
| Markdown produced | 1,446,877 bytes (1.38 MiB), ~1,653 bytes/page |
| positioned text runs | 149,334 |
| image items | 696 |
| pages with detected tables | 214 |
| pages with detected columns | 255 |
| figure captions (`**Figure N.M**`) | 585 |
| exercise sections (`#### N.N EXERCISES`) | 13 + 12 review sections |
| `Solution` blocks | 327 |
| heading tiers emitted | 1×`#`, 2×`##`, 9×`###`, 131×`####`, 2305×`#####` |
| math regions found (our detector) | 24,196 on 820 of 875 pages |

Timings, one-off ingest of the whole book on this machine (4 cores, no GPU, three other workers
building at the same time), `release-quick` profile, `cargo run -p larry-kb --example kb_demo`:

| Stage | Time | Note |
|---|---|---|
| detect + per-page Markdown | 28.9 s | one full parse of 875 pages |
| positioned text + outline + folios | (inside the 28.9 s above for detection; the demo's `extract` figure is text + items) | 149,334 runs, `/Outlines`, `/MediaBox` |
| formula regions → LaTeX | 79.9 s | 13,070 regions, one extra document pass plus glyph analysis |
| embed 1,411 chunks | 100 ms | 0.07 ms per chunk, 256-d |
| write SQLite (FTS5 + 1,411 vectors) | 587 ms | 1,411 chunks, 8.1 MiB database |
| **total, one-off** | **174 s** | 875 pages → 1,411 chunks |

The math pass is the cost: pdf-inspector re-parses the document and rebuilds glyph geometry for every
region. It is worth it once per ingest (about 90 s per 875 pages, ~0.1 s/page) and can run in the
background ingest worker; an incremental re-ingest of an unchanged file is a hash compare (118 ms).
Numbers on this box vary by ±2× with load: an earlier run of the same binary measured 31.7 s / 72.8 s.

### 2.4 What extraction gets right and wrong

Right:
* **Headings.** `#### 3.6 | The Chain Rule`, `##### Deriving the Chain Rule`, `##### Learning Objectives`.
  Chapter running heads come through as plain text (`Chapter 3 | Derivatives`) and must be dropped.
* **Numbered learning objectives.** `**3.6.1** State the chain rule …` — the book numbers its own
  objectives per section. This is free, authoritative alignment material (§7).
* **Examples and solutions.** `**Example 3.8**` blocks followed by `Solution`, `Analysis`, `Checkpoint`
  (327 `Solution` occurrences).
* **Figure captions.** `**Figure 3.12** The graph of …` (585 of them), always with the figure number.
* **Tables.** 214 pages detected with tables, including the "Learning Objectives" boxes as two-column
  Markdown tables — an artefact, but a *useful* one (the objective text stays parseable).
* **Per-page OCR routing.** 5 of 875 pages flagged (`2, 7, 505, 777, 801` — cover/part pages and plates).

Wrong, and needing repair:
* **Math.** See §4. Everything inline is flattened: `sin ⎛⎝ x 3⎞⎠`, `*h*′ (*a*) = *x* lim → *ax* − *a*`,
  fraction bars become `<u>…</u>` underline spans. Not usable for teaching or for `$…$` citations.
* **Running heads inside paragraphs** split a sentence across a page break.
* **Sidebar/box interleaving.** A "figure with side notes" arrives as a table of fragments
  (`|In other words, if|||(h x||) = sin|…`).
* **Reading order across columns.** 255 pages are flagged multi-column; the flow is mostly right but
  boxes and margin notes interleave — fine for retrieval, not as a verbatim source, which is why a
  citation is a locator and the tutor re-opens the page.

## 3. Formula pipeline (selection, LaTeX, fallback)

### 3.1 Selection

A math *region* is a maximal run of consecutive `TextItem`s on one baseline whose characters are at least
60% from a math face and at least 2 chars long. Math faces in this book, by character count:

| Font | Characters | Role |
|---|---|---|
| `PXAAAJ+LiberationSerif` | 718,658 | body serif |
| `STIXGeneral-Regular` | 208,754 | math upright: digits, parentheses, operators |
| `PXAAAI+LiberationSans` | 94,656 | headings and captions |
| `PXAAAF+LiberationSans-Bold` | 59,946 | bold labels, exercise numbers |
| `STIXGeneral-Italic` | 48,991 | math variables (`x`, `h`, `f`) |
| `PXAAAM+LiberationSerif-Bold` | 11,003 | body bold |
| `STIXSizeOneSym-Regular` | 10,962 | big operators and delimiters (`lim`, `∑`, `∫`, `⎛⎝`) |
| `PXAAAK+LiberationSerif-Italic` | 3,618 | italic prose (titles) |
| `STIXGeneral-Bold`, `STIXGeneral-BoldItalic` | 1,120 | bold math |

Two facts follow. (1) The book is set in STIX, so the math-font test must include `stix`, and **any** STIX
character is math — 208k of them, i.e. a quarter of the book's characters are inside formulas. (2) The
prose fonts are Liberation, so a region is unambiguous on this book; on a book set entirely in STIX the
test would need the symbol-density rule as well, which is why both are in the predicate.

The font test is a name list, deliberately generous: `stix`, `cmmi`, `cmsy`, `cmex`, `msam`, `msbm`,
`math`, `symbol`, `eufm`, `mtmi`, `mtsy`, `rsfs`, `lasy`, `wasy`. Display equations are the same test on
a line that is mostly math; inline math is the same test on a short run inside a prose line.

### 3.2 Recognition

`pdf_inspector::extract_math_latex_in_regions_mem(bytes, &[(page0, rects)], PositionFrame::Sheet)` reads
the glyphs in each rect and rebuilds one line of LaTeX: sub/superscripts from baselines and sizes, limits
of large operators, accents, delimiters built from pieces. Each region comes back with a `MathGate`:
`pass`, `no_glyphs`, `invisible` (OCR layer), `unmapped` (>10% undecodable glyphs), `non_math_fonts`
(<60% math glyphs and a page with almost no math glyphs — an OCR text layer). Fractions, radicals,
matrices and multi-line displays are **not** rebuilt by pdf-inspector.

So the pipeline is:
1. region passes pdf-inspector's gate **and the span-quality gate of §4.2** (balanced braces, no
   delimiter residue, length sane) → `$…$` inline, `$$…$$` on its own line for a display region;
2. gate fails or the region spans several lines (a fraction stack, an integral with limits, a matrix):
   mark the region for the *crop* path and keep the ocr-ish text under it in a comment
   (`<!-- eq: fallback crop media/…png -->`), so the tutor sees the picture and the learner never sees
   broken math;
3. inserting into the chunk Markdown replaces the original glyph run, not the whole line, so surrounding
   prose survives.

### 3.3 The crop path and the optional recognizer

The crop path needs PDFium only. `firecrawl-pdfium` renders the page at a DPI whose long side stops at
1600 px (300 dpi cap, as LearnHarness's `pdf-figure.ts` does), then crops the region rect:

* Formula region → `sources/.index/media/<source>/<page>-f<n>.png`, referenced from the chunk as
  `![eq p278](media/calculus-vol1/278-f1.png)`.
* Figure region → `…/<page>-<n>.png` (§5).

For *scanned* books the picture must become LaTeX. That is the `ort` step, not implemented here (no
model was run in this spike). What is needed, precisely:

| Piece | Value |
|---|---|
| Candidate 1 | **PP-FormulaNet-S**, Apache-2.0, `huggingface.co/PaddlePaddle/PP-FormulaNet-S` (Paddle weights; export with `paddle2onnx`, or take PaddleOCR's ONNX inference model). Small variant: ~150 M params class, single-line LaTeX. |
| Candidate 2 | **pix2tex / LaTeX-OCR**, MIT (`github.com/lukas-blecher/LaTeX-OCR`); community ONNX exports exist; heavier, best on printed math. |
| Candidate 3 | **UniMERNet**, Apache-2.0; strongest on complex formulas, ~0.6 B params, too slow for interactive use on CPU. |
| Runtime | `ort` 2.0.0-rc (ONNX Runtime), dynamically loaded: `ORT_DYLIB_PATH`, ~11 MiB `libonnxruntime.so` per platform, same on-demand story as PDFium. |
| Input | RGB crop, square-padded to 384×384 (PP-FormulaNet) / 448×448 (pix2tex), normalised, no colour. |
| Latency | 5–20 MFLOPs/px class model on a 4-core CPU: ~40–120 ms per formula for the S variants, ~0.5–2 s for UniMERNet. Estimated from parameter count and the usual CPU rates, **not measured here**. |
| Budget | A 300-page scanned chapter set with ~5 k formulas ≈ 5–10 min one-off at 100 ms each; run in the background ingest worker, cache by region hash. |

Decision: born-digital textbooks (every OpenStax book) never need this. OCR + formula recognition is a
per-source opt-in (`ocr = "never" | "auto" | "always"`), gated by pdf-inspector's per-page routing.

## 4. What formulas actually look like

### 4.1 Before (pdf-inspector Markdown, §3.6 The Chain Rule, pp. 289–290)

The chain rule's own statement, as Markdown:

```text
*h*(*x*) = ⎛⎝ *f* ∘ *g* ⎞⎠
```

The derivation's limit, as Markdown:

```text
<u>sin</u> ⎛ <u>⎝</u> <u>x</u> 3⎞ <u>⎠− sin</u> ⎛ <u>⎝</u> <u>a</u> 3⎞ <u>⎠</u> *h*′ (*a*) = *x* lim → *ax* − *a*.
```

A worked example's derivative, with a fraction that became an underline pair:

```text
*h*′ (*x*) = <u>−12</u> 2 <u>x</u> 3. (3*x* + 1)
```

`lim sin x/x = 1` (p. 250), with the subscript `x → 0` moved to the end of the sentence:

```text
Thus, it is fairly reasonable to conclude that lim <u>sin</u> *x* <u>x</u> = 1. A calculator or
computer-generated graph of *x* → 0 <u>(sinx)</u> *f* (*x*) = *x* would be similar to that shown in
**Figure 2.13**, and it confirms our estimate.
```

A theorem heading:

```text
##### <u>Theorem 3.8: The Derivatives of sin x and cos x</u>
```

A limit inside an exercise statement:

```text
##### 3.34⎛ 3 ⎞4 Find the derivative of *h*(*x*) =⎝2*x* + 2*x* − 1⎠.
```

Reading: the *characters* are all there and the *order* is mostly right, so lexical search still works;
the *notation* is gone. `⎛⎝ … ⎞⎠` is a delimited group rendered from pieces, `<u>…</u>` is a fraction bar
detected as an underline, `*x* lim → *ax* − *a*` is `lim_{x→a}` with the subscript flattened, and
`sin*x*` is `sin x` without its argument's parentheses. Nothing here can be shown to a learner or
turned back into `\frac{…}{…}` by a text model.

### 4.2 After: the span-quality gate, and what it lets through

The gate is `larry_kb::math::quality(latex, raw) -> Result<(), &'static str>`: a pure predicate over one
span, no dependency, no I/O, so the same function gates a span from any extractor and the audit inside
`Kb::ingest` can re-run it over what was actually stored. A span that fails keeps its plain Markdown (and
its figure crop); it never reaches a learner as `$…$`. Every region records a `SpanVerdict`
(`accepted` / `gate_refused` / `bad_latex` / `unmatched`) and a reason, which is what the report counts.

| Refusal family | What it catches | Regions |
|---|---|---|
| delimiter residue | an assembled big delimiter (`⎛⎝`, `⎫⎬`) or a stray `$` | 5,955 |
| another formula on the line | the plan overlaps a neighbour, so one of the two is dropped | 2,551 |
| a script with nothing to attach to | `_x\lim…`, `^{⎧⎨}`, a script with no base | 1,713 |
| run-together prose | 18+ letters with no gap: `Wecanfindaformulafor(g\circ f)(x)` | 1,181 |
| unbalanced parentheses | `\lim_+(x-1` — half of a construct | 554 |
| longer than the text it replaces | the span grew past 3× the glyphs it replaces | 373 |
| words inside a formula | three 4+ letter words outside a command: `\mathbf{Figure}`, `thatiswhy` | 202 |
| stray dollar / unbalanced brackets / unbalanced braces | `\$5`, `[0,\infty)=`, `\frac{` | 32 / 24 / 7 |
| pdf-inspector's own gate | `non_math_fonts`, `invisible`, `unmapped` | 1 |

**Before and after, on the same book and the same extractor:**

| | Phase 1 (no gate) | Phase 2 (gate) |
|---|---|---|
| `$…$` spans in the stored chunks | 10,688 | **2,547** |
| of those, suspicious (residue, unbalanced brace, stray `$`, empty) | 3,120 (29 %) | **0** |
| chunks with at least one suspicious span | 618 of 1,142 (54 %) | **0** of 1,391 |
| regions written as LaTeX | 13,069 | 2,906 of 12,948 found |

The second row is not a manual audit; it is `math::spans_in(chunk.text)` + `math::quality` over every
chunk as it is stored, run inside `ingest` and reported as `formulas_in_chunks` /
`formulas_in_chunks_bad`. The demo prints `gate 2547 spans in chunks, 0 refused there (must be 0)`, and
`learn_source_ingest`'s report carries the same two numbers, so a regression on a different publisher
shows up as a count in the tool result instead of in a learner's face.

**What still reaches a learner, honestly.** The gate is a floor, not a guarantee: it removes the shapes
that are unambiguously broken (unassembled delimiters, half-built constructs, prose in a formula), and it
does not make a bad region correct. From the index, accepted spans include:

```text
$$88.g(x)=x$$                     p. 67, an exercise: correct
$$81.f(x)=2-3x$$                  p. 253, an exercise: correct
$$\int u^4du=_5^{u^5}+C$$         p. 593, an antiderivative: the 1/5 is pulled into a subscript
$$\int^2e^{1-x}dx=-\int^{-1}e^udu$$   p. 606, substitution: limits set beside the sign, not on it
```

and also spans that pass every syntactic check while moving or missing a glyph the region cut off: the
`1/5` above became a subscript, and `\lim_{\rightarrow3}` appears where the book sets `x → 3` beside the
operator (`y=x^s` for `y=x^x` is the same shape). Fractions, radicals, matrices and multi-line displays are
never rebuilt by pdf-inspector: those keep a crop, and the text around them is untouched. So: **every formula a learner sees is syntactically sound, roughly 70 % of
the book's formulas are not shown as LaTeX, and of those shown, some are semantically incomplete.** The
fix for the last part is not a looser gate; it is §3.3's recognizer, which reads the crop instead of the
glyph runs.

## 5. Figures and tables as media

1. **Find them.** pdf-inspector reports `ItemType::Image` items with page and box; captions are
   `**Figure N.M**` lines. Match each caption to the nearest image item above it on the same page
   (`y` greater, within 400 pt), else to the nearest image item before the caption in reading order.
2. **Crop them.** Render the page once at 300 dpi (long side ≤1600 px) and crop the union of the image
   items plus a 6 pt margin, or, when no image item is found (vector drawings: graphs, diagrams are often
   vector), the box between the caption's top and the previous text block's bottom, clipped to the column
   x-range.
3. **Store them** as PNG under
   `<subject>/sources/.index/media/<source>/<page>-<source>-f<id>.png`, one row in
   `figures` with `{source, page, number, caption, path}`, and a `chunk_figures` link so the chunk that
   discusses the figure carries `![Figure 3.12 …](media/…/287-1.png)`.
4. **Serve them** to the tutor: `open_locator` returns `media: [path, …]`; the lesson renderer can show
   the image, and later annotate it (LearnHarness crops by page fraction and stores the crop box — the
   same shape we persist, so annotations survive re-indexing as long as the page hash matches).
5. **Tables** are left as Markdown in the chunk (they carry meaning for retrieval, e.g. sign tables,
   derivative rules). A table that is a maths display (the box artefact in §2.4) is treated as a formula
   crop instead.

## 6. Chunking

Input: the per-page Markdown, with headings, math replaced by `$…$`/`$$…$$`, figure captions replaced by
image links, running heads removed.

* **Boundaries.** A chunk never crosses a section (`#### N.N …`). Within a section, blocks are appended
  until 300–800 tokens (`tiktoken`-free estimate: words × 1.3, plus 4 tokens per formula).
* **Splitting.** Over-long sections split at `#####` sub-headings, else at paragraph ends, else at
  sentence ends. Formula/table/figure blocks are atomic (never split a `$$…$$` or a caption from its
  image).
* **Overlap.** The last ~80 tokens of a chunk seed the next one, but only whole blocks.
* **Id.** `chunk_id = "ch_" + blake3(source_id ‖ page_start ‖ page_end ‖ section_path ‖ text)[..16]`.
  Content-addressed, so re-ingesting an unchanged book reproduces the ids, and editing a chunk's text
  yields a new id (the anchors keep their own record of what changed).
* **Locator.** `{ "source": "calculus-vol1", "pages": [278, 279], "section": ["3", "3.6 The Chain Rule"] }`,
  with `pdf_pages` alongside. Page numbers are the **printed** folio when it can be recovered (see below),
  the PDF page otherwise; both are stored.

Printed folio: pdf-inspector drops page numbers from Markdown, so the folio comes from `TextItem`s: a
short numeric run in the bottom 60 pt or top 60 pt of the page, matching `^\d{1,4}$`, taking the value that
makes the offset `folio − pdf_page` most common across the book; front matter keeps `page: null` and is
cited by PDF page (`"pdf p. 12"`). PDFium's `page_label(index)` is used when the book has `/PageLabels`
(this one does not).

## 7. Retrieval

### 7.1 Store

One SQLite file per subject, `<subject>/sources/.index/kb.sqlite`:

```
sources(id, title, path, kind, sha256, pages, bytes, license, indexed_at, meta_json)
chunks(id, source_id, ordinal, page_start, page_end, pdf_page_start, section_path, headings,
       kind, text, tokens, char_count)
chunks_fts USING fts5(text, section_path, content='chunks', content_rowid='rowid',
                      tokenize='porter unicode61')            -- external content + triggers
vectors(chunk_id, dim, quant, data BLOB)                       -- f32 or int8
figures(id, source_id, page, number, caption, path, w, h)
exercises(id, source_id, page, number, statement, answer, section_path, subskills_json)
anchors(id, target_kind, target_id, chunk_id, score, status, note, updated_at)
meta(key, value)                                               -- schema_version, model, dim, built_by
```

* BM25: `SELECT rowid, bm25(chunks_fts, 1.0, 2.0) FROM chunks_fts WHERE chunks_fts MATCH ?`.
  Column weights: text 1.0, section path 2.0 (a section path is a title, and titles earn weight).
* Vectors: `dim = 256`, `quant = i8` (per-vector max scale) → 256 B/chunk; brute-force cosine in Rust
  (dot on normalized i8→f32), no SIMD tricks, no ANN index.
* Fusion: reciprocal rank fusion, `score = Σ 1/(60 + rank_i)`, over the BM25 list and the cosine list,
  `k_dense = 50`, `k_bm25 = 50`, final `k`.
* Optionally, the same RRF over a third list: chunks whose `section_path` matches a query's anchor
  (`anchors_for` first) — used by the tutor's "show me where the book teaches this" tool.

### 7.2 Embedding model choice

| Option | Size on disk | Vector | Runtime | Speed here | Licence |
|---|---|---|---|---|---|
| **model2vec `potion-base-8M`** (chosen) | 28 MiB weights + 0.7 MiB tokenizer + 0.2 KiB config | 256-d | pure Rust, `model2vec-rs`, no ONNX | 1,411 chunks in **100 ms** (0.07 ms/chunk); 1 query ≈ 0.3 ms | MIT |
| model2vec `potion-base-32M` | 123 MiB weights | 256-d | same | same per token, ~4× the load time | MIT |
| `fastembed` + bge-small-en-v1.5 (ONNX) | ~133 MiB model + 11 MiB ONNX Runtime | 384-d | ONNX Runtime, `ort` | 5–20× slower on CPU; needs a dylib per platform | MIT |
| `ort` + e5-small-v2 (ONNX) | 126 MiB fp32 | 384-d | ONNX Runtime | as above | MIT |
| `hf-hub` + remote API | 0 | — | network | ~100 ms/query, needs a key | — |

Measured on this machine: the static model loads in **0.4 s** (528 ms including opening the index), and
encoding 1,411 chunks takes 100 ms. The per-query encode is lost in the noise next to the SQLite reads:
lexical 2.0 ms, dense 2.2 ms, hybrid 3.6 ms for `top-3` over 1,411 chunks (brute-force cosine over
1,411 × 256 int8 = 0.36 M multiply-adds). A 32× larger textbook would still be under 50 ms brute force;
an ANN index is not worth the dependency at this size.

Quality: static embeddings are weak on short, formula-dense text and on rare proper nouns — they trade
recall for being free. That is the right trade here because the **BM25 half is exact** (a query for
`chain rule` finds the literal phrase) and the dense half only has to *reorder*; and because anchors are
confirmed by an agent before anything is taught from them (§8). If a subject turns out to need more,
`potion-base-32M` is a two-line change (`ModelSpec`), no store migration but a full re-embed.

What did **not** work / was rejected:
* `model2vec-rs` with its default features pulls `onig` (C++ oniguruma) and `hf-hub`; we build it with
  `fancy-regex` and download ourselves, so the crate stays pure Rust.
* The model's `config.json` sets `seq_length`, not `max_length`, so `model2vec-rs` would silently cut at
  512 tokens; we set 2,048 explicitly (an 800-token chunk with headings).
* `fastembed`/`ort` were not built here: the ONNX Runtime download and the per-platform dylib are a real
  distribution cost (the same problem PDFium has, §14), and nothing in the measurements justified it.

### 7.3 Model download

Plain HTTPS with `ureq` (no `hf-hub`, no async runtime, ~40 lines): `GET
https://huggingface.co/minishlab/potion-base-8M/resolve/main/<file>` for `config.json`,
`model.safetensors`, `tokenizer.json`, `.sha256` verified against a pinned digest, written atomically to
`<app-data>/models/potion-base-8M/`. `HF_TOKEN` is honoured when set (gated models). `hf-hub` would give
the cache layout and resume for free but pulls `tokio`, `reqwest` and a lock-file protocol for three
files; we take the 40 lines. Model licences: potion-* MIT; bge-small MIT; e5 MIT; PP-FormulaNet Apache-2.0;
pix2tex MIT; UniMERNet Apache-2.0.

## 8. Anchoring to the curriculum

### 8.1 Targets

`curriculum/curriculum-map.md` rows (units, PLAN §3) and `objectives/<slug>/skill-map.json` subskills.
Nothing new is invented: an anchor points at an existing `unit` or `subskill` id.

### 8.2 Two stages

**Stage 1 — propose (cheap, no model call).** For each target, build the query text from its name plus
outcome/evidence text, embed it, and take the top `k = 5` chunks by cosine plus the top 5 by BM25. Write
each as an anchor with `status: "proposed"`, `score` (RRF + cosine), and a 240-char `note` (the chunk's
first sentence). Cheap enough to redo on every index change.

**Stage 2 — confirm (agent).** `source-indexer` receives `anchors_for(subskill)` — the proposed chunks
with locators and notes — and either confirms (mark `confirmed`, add `reason`, `quote`, `page`) or
rejects (mark `rejected`, with a reason that suppresses the pair on the next proposal). The agent must
open the locator before confirming; `open_locator` is the tool. Confirmation is the *only* thing that
lets a lesson claim "the book covers this here".

Extra signal, specific to OpenStax: the book numbers its own objectives (`**3.6.1** State the chain rule
…`). When a subskill's text closely matches a `**N.N.k**` objective line, that is a high-confidence
proposal with `source: "book-objective"` — cheaper and better than embeddings.

### 8.3 File

`sources/anchors.json` (written atomically, human-editable):

```json
{ "version": 1, "source_hash": "…", "updated": "2026-12-06T…Z",
  "targets": [
    { "kind": "subskill", "id": "chain-rule", "name": "Chain rule",
      "anchors": [
        { "chunk": "ch_1f3c…", "locator": {"source": "calculus-vol1", "pages": [278, 279],
            "section": ["3", "3.6 The Chain Rule"]},
          "score": 0.72, "status": "confirmed", "by": "source-indexer",
          "quote": "Instead, we use the chain rule, which states that …",
          "reason": "The section derives and states the rule.", "updated": "…" } ] } ] }
```

`source_hash` is the index fingerprint; a mismatch demotes `confirmed` to `stale` rather than silently
dropping the agent's work.

## 9. Exercise bank

Textbook exercises with the book's answer become practice problems whose **committed solution is the
book's** — not the model's.

* Extraction: a `#### N.N EXERCISES` heading starts a run of numbered items (`**389**.` or `##### 389.`);
  the trailing `Answer Key` run gives `**389**. <answer>`. Items with an answer get
  `answer_source: "book"`; items marked "Answers may vary" are skipped. Worked `Example N.M` +
  `Solution` pairs are extracted separately as *solved examples* (great for teaching, not for practice).
* Measured on this book: 1,030 exercises found (2,305 `#####` headings are mostly exercise numbers),
  161 paired with the book's answer (chapter 6: 146 written as problem files). The pairing is
  approximate — see §13; the mechanics are proven, the per-chapter answer-key alignment is not.
* Placement: an exercise belongs to the objective whose subskill anchors overlap its section's chunks.
  Statement + answer land in `objectives/<obj>/problems/<id>.json`, in the format `larry-library` already
  writes (`statement`, `solution`, `outcome`, `created`), with two extra fields Larry's `Problem` gains:
  `source` (locator) and `answer_source` ("book" | "agent").
* Formulas in statements/answers are the LaTeX from §3; if a formula failed the gate, the exercise is
  stored with its crop image and `answer_source: "book-image"` — usable for the tutor, not for grading.

## 10. Agent-facing API

`larry-kb` is headless, sync, `#![forbid(unsafe_code)]`, and returns plain structs; `larry-mcp` exposes
them as tools.

```rust
let kb = Kb::open(&subject_dir)?;                       // opens .index/kb.sqlite
let report = kb.ingest(&sources_dir, &IngestOptions::text_only())?;  // incremental via sha256
let hits = kb.search("limit of sin x over x", 5)?;      // Vec<Hit>
for hit in hits { println!("{}");
    println!("  {}", kb.cite(&hit.chunk_id)?); }        // "Calculus Vol 1 §3.6, p. 278"
let passage = kb.open_locator(&hit.locator)?;          // text, markdown, figures, neighbours
let anchors = kb.anchors_for("chain-rule")?;           // confirmed first, then proposed
kb.write_anchors(&anchors)?;                           // sources/anchors.json
```

**Shipped (`crates/larry-mcp/src/tools/source.rs`).** Two tools, because two are enough to teach with:

| MCP tool | Args | Returns |
|---|---|---|
| `learn_source_search` | `subject?`, `query`, `k` (default 5, ≤ 12) | per passage: `id`, `score`, `cite` (`Calculus Volume 1 §3.6, p. 290`), `locator {source, pages, pdf_pages, section}`, `title`, `kind`, `text` (≤ 1200 chars, math as `$…$`), `figures [{id, number, caption, page, media}]`, `withheld` |
| `learn_source_ingest` | `subject?`, `path` **or** `job`, `license?` | start: `job`, `state: running`, `poll` instruction, at once. Poll: `state running|done|failed`, `stage` (the phase, human-readable), `elapsed_seconds`, `report` (pages, chunks, formulas, refused, figures, crops, exercises, answered, `db_bytes`, per-phase ms) |

`learn_source_search` is `read_only: true` (the app may render it without a permission prompt);
`learn_source_ingest` is not, and asks the learner first in its description: the file is theirs.

**Ingest never blocks the MCP loop.** `Sources::start` spawns one named thread per job and returns an
id; the thread reports through `Kb::ingest_with(path, options, &mut |line| …)`, which the tool turns
into `stage`. Measured phases on Calculus Vol 1: `extracting text from a 42 MiB PDF` → `875 pages,
34414 ms of layout` → `reading formula regions as LaTeX` → `3675 formulas in the Markdown of 10268
found, 6592 refused` → `building the section tree, figures and exercises` → `chunking 343 figures,
965 exercises` → `embedding 1371 chunks` → `writing the index` → `1371 chunks in the index`. Polling
costs one lock and no I/O beyond a `BTreeMap` read.

**The other four are specified, not shipped** (`learn_source_open`, `learn_source_anchors`,
`learn_source_anchor_set`, `learn_source_catalog`). They are one method each on `Kb`
(`open_locator`, `anchors_for`, `write_anchors`, catalog rows) and were deliberately left out of this
phase: a search that cites and a job that indexes are what a lesson needs, and each extra tool is a
description the model reads up front. `open_locator` is already reachable through
`learn_source_search`'s `text` + `figures`.

**The open-question guard (SOCRATIC.md §3.2).** A tutor may cite and quote the book but must not paste
the answer to the question the learner is working on. `learn_source_search` therefore reads the
objective's **pending** problems (`Objective::problems()`, `problem.is_pending()`) and, for each hit,
compares the passage with each committed `solution` using the same test `learn_viz_check` uses on a
figure: six consecutive words (`tools/viz.rs`'s `leaks_into`, repeated in `tools/source.rs` so the two
cannot drift silently). A hit that repeats the solution comes back `withheld: true`, `text: null`, and
a `why` naming the problem:

```json
{ "cite": "Calculus Volume 1 §3.6, p. 290", "withheld": true, "text": null,
  "why": "this passage repeats the answer committed for `differentiate-h-x-cos-5x-2` (\"Differentiate h(x) = cos(5x^2)\"), which the learner is still working on: cite the section, do not quote the passage, and keep asking" }
```

The citation stays, so the tutor can still point at `§3.6`; only the words are withheld. A concluded
problem stops gating: the answer is the learner's to check against the book, and `learn_conclude`
already records the outcome before the reveal. `examples/source_smoke.rs` prints both states (a hit
withheld after a problem is posed, and the same hit returned once nothing is pending).

**Code mode sees the same corpus.** `larry-codemode` defines `KbProvider` (`name`, `note`, `search`,
`anchors`) and ships `NoKb`; this crate implements it (`crates/larry-mcp/src/source.rs`,
`KbSource`) over the same `Sources` cache, and `tools/code.rs::mode()` builds its `OnceLock<CodeMode>`
with `CodeMode::with_kb(… )`. So `larry.kb.search("chain rule intuition", 3)` in a `learn_code` script
returns the same locators as the tool, and a subject with nothing indexed returns `[]` while
`larry.context().kb` carries `NO_KB_NOTE` — an empty list never masquerades as "no match". The adapter
lives in `larry-mcp`, not `larry-kb`: `larry-codemode` depends on the PsychoScript VM, `larry-kb` must
stay light (it is the crate the app links for ingestion), and `larry-mcp` already depends on both.

**Cite format.** `"<Book short title> §<section>, p. <folio>"`, e.g. `Calculus Vol 1 §3.6, p. 278`;
add `–<end page>` for a range, `, Fig. 3.12` for a figure, `, Ex. 389` for an exercise. Section is the
book's own (`§3.6`), not Larry's, so the learner can find it in their copy. A PDF-page-only citation is
`"Calculus Vol 1 p. 12 (PDF)"`.

**How it plugs into code mode.** The code-mode runtime (worker R1, `larry-codemode`) runs TS in a
sandbox with a declared capability surface. `larry-kb` publishes its API as a typed module (`kb.d.ts`)
whose functions are the five tools above plus `kb.source.cite(chunkId)`; the runtime bridges them to the
same sync `Kb` handle the MCP server uses. That gives the agent one loop — *search → open → reason →
cite* — usable both as tool calls and as one script that reads 20 passages and prints the 3 that matter,
without 20 round trips. The store is a plain file, so a code-mode script can also read `anchors.json`
and `catalog.md` directly with the filesystem capability.

## 11. On-disk layout

```
<subject>/sources/
  catalog.md                       human + agent readable source table (codex-learn format)
  index.md                         one line per source: what it covers, where (codex-learn locators)
  calculus-vol1.pdf                the learner's file, untouched
  anchors.json                     unit/subskill → chunks, status proposed|confirmed
  .index/
    kb.sqlite                      sources, chunks, FTS5, vectors, figures, exercises, anchors
    media/calculus-vol1/287-1.png  figure crops (PNG, ≤1600 px long side)
    media/calculus-vol1/278-f1.png formula fallback crops
    source.json                    {sha256, pages, extractor version, model id, built_at}
```

Incremental: `sha256(file)` compared with `sources.sha256`; unchanged → nothing, changed → delete that
source's chunks/vectors/figures (cascade by `source_id`, not by wiping the DB), re-extract, re-embed only
the new chunk ids (`vectors` rows whose id survived are kept). The whole index is disposable: deleting
`.index/` costs one re-ingest, never the learner's files.

`catalog.md` is the codex-learn table, extended with the index state:

```markdown
| ID | Source | Type | Authority and scope | Relevant units | Location | Notes |
|---|---|---|---|---|---|---|
| calculus-vol1 | Calculus Volume 1 (OpenStax) | textbook, CC BY 4.0 | course reference | Units 1–4 | `calculus-vol1.pdf` | cite page numbers; 875 pp; indexed 2026-12-06 |
```

`index.md` is a locator map, not a summary: `## calculus-vol1` then `- §3.6 The Chain Rule — pp. 287–298
— chunks 42–51 — objectives: chain-rule, composition`.

## 12. Spike output

`cargo run --profile release-quick -p larry-kb --example kb_demo -- <subject> <pdf> <models>`, with
`PDFIUM_LIB_PATH` pointing at the pinned `libpdfium.so`. Trimmed; full transcripts in
`target/kb-sandbox/logs/final4.log` (this run) and `final3.log` (the same code on a quieter box).

```text
=== open ===
model   minishlab/potion-base-8M (dense: true)
open    788 ms

=== ingest ===
pages        875
chunks       1391  (store 1391 / vectors 1391)
formulas     12948 regions: 2906 replaced, 1 refused (pdf-inspector gate), 10041 bad latex, 10540 unmatched
gate         2547 spans in chunks, 0 refused there (must be 0)
reasons      [(not on one line, 7989), (delimiter residue, 5955), (same line covered, 2551),
              (dangling script, 1713), (run-together prose, 1181), (unbalanced parens, 554),
              (longer than its text, 373), (words in a formula, 202), (stray $, 32), (brackets, 24),
              (braces, 7), (non_math_fonts, 1)]
figures      343 captions, 343 crops
exercises    999 found, 154 with a book answer
timings      extract 66894 ms · math 210499 ms · embed 468 ms · store 650 ms · total 389440 ms
disk         3946776 bytes (3.8 MiB)
folio offset -8 (votes [(-8, 866), (-30, 3), (-39, 2)])

=== queries ===

> chain rule intuition
  1.  0.0328  Calculus Volume 1 §3.6, p. 290  [ch_005e9f3910da0ed3]
     ## 3.6 The Chain Rule › Combining the Chain Rule with Other Rules Now that we can combine the chain rule and the power rule, we examine how to combine…
  2.  0.0320  Calculus Volume 1 §3.6, p. 295  [ch_1e6c374536294db5]
     ## 3.6 The Chain Rule › Using the Chain Rule with Functional Values $$Leth(x)=f$$
  3.  0.0318  Calculus Volume 1 §3.6, p. 292  [ch_c27b9c4ddfbc82cb]
     ## 3.6 The Chain Rule › Combining the Chain Rule with the Product Rule Find the derivative of *h*(*x*) = (2*x* + 1)5 (3*x* − 2)7.
  3 hits in 14001 µs

> limit of sin x over x
  1.  0.0308  Calculus Volume 1 §2.2, p. 142  [ch_efd07527dcf54597]
  2.  0.0292  Calculus Volume 1 §4.8, p. 464  [ch_9bdb9564ef7c78cb]
  3.  0.0288  Calculus Volume 1 §3.5, p. 278  [ch_730d8dc6a811a434]     3 hits in 23705 µs

> related rates ladder problem
  1.  0.0323  Calculus Volume 1 §4.1, p. 501  [ch_f9866e48fa22378d]   (review exercises)
  2.  0.0323  Calculus Volume 1 §4.1, p. 342  [ch_437007614bce00dd]
  3.  0.0315  Calculus Volume 1 §4.1, p. 343  [ch_400524ce0235549f]     3 hits in 22034 µs

> derivative of a composite function proof     → §3.6 p. 293, §1.1 p. 21, §3.6 p. 287
> linear approximation and differentials        → §4.2 p. 356, §4.2 p. 355, §4.2 p. 360

=== lexical vs dense ("related rates ladder", top-3) ===
Lexical: 3 in 5513 µs → Calculus Volume 1 §1.3, p. 67      (false positive: "ladder" is not a chapter-1 word)
Dense:   3 in 5969 µs → Calculus Volume 1 §4.1, p. 501
Hybrid:  3 in 14927 µs → Calculus Volume 1 §1.3, p. 67

=== open a locator ===
cite    Calculus Volume 1 §3.6, p. 290
section Front matter › Chapter Opener: Estimating Rate of Change of Velocity › 3.6 The Chain Rule › Combining the Chain Rule with Other Rules
pages   pdf [298] / printed [290]
tokens  78     figures []

=== exercise bank ===
chapter 6 problems with a book answer: 140
  id        calculus-vol1-e6-39
  statement [T] y = x
  solution  Add the numbers to get 8.1-in. net increase.
written to …/objectives/calculus-1-foundations/problems: 140 files

=== anchor a curriculum map ===
proposed 4 targets in 185 ms
Unit 1: Limits and continuity (unit-1-limits-and-continuity)
  0.0305 proposed  2.3 The Limit Laws  p.[218, 219]
  0.0304 proposed  Learning Objectives  p.[168]
  0.0300 proposed  2.4 Continuity  p.[219]
  0.0282 proposed  Applying the Squeeze Theorem  p.[179]
Unit 3: Differentiation rules → §3.6 learning objectives (0.0311), §3.3 objectives (0.0303),
  "Rule: Chain Rule for a Composition of Three Functions" p.302, "The Quotient Rule" p.264
confirmed unit-3-differentiation-rules → Calculus Volume 1 §3.6, p. 287 (1 confirmed anchor)
anchors.json: 14,948 bytes, 4 targets

=== media ===
343 crops under …/.index/media/calculus-vol1, 18,959.9 KiB total, 55 KiB average
  105-calculus-vol1-f39.png · 287-calculus-vol1-f115.png · …
```

Why the numbers look like they do:
* **2,906 of 12,948 regions become LaTeX**, 10,041 are refused (§4.2) and 2,551 lose a same-line
  overlap: two display regions on one line cannot both be written, and the leftmost wins.
* **Crops are named page-first and id-carrying** (`287-calculus-vol1-f115.png`): 343 captions → 343 files.
  The phase-1 name (`287-1.png`) produced 330, because it numbered per page and two captions collided.
* **Timings under load.** This run shared the box with a `cargo clippy` (extract 67 s, math 210 s, total
  389 s); the same code on a quiet run measured 30 s + 106 s = 205 s, and an unchanged re-ingest is 199 ms.
* **Hybrid vs dense on "related rates ladder".** Dense alone puts §4.1 on top; hybrid ranks the chapter-1
  false positive first because BM25 also found "ladder" in §1.3 and RRF rewards agreement. It is the one
  query in the set where fusion hurts, and it is worth watching: a lexical hit whose *section path* is
  unrelated to the query's subject is a candidate for a small section-aware prior.
* **Anchor proposals are topic candidates, not page-precise answers**: Unit 3's are the §3.6 objectives,
  the §3.3 objectives and the three-function chain rule — what the `source-indexer` agent confirms.

## 13. Verification

Run from the repo root with `TMPDIR=$PWD/target/tmp` (never `/tmp`: the tmpfs is small and
`libsqlite3-sys`'s build fails there), always `nice -n 19 … -j 2`.

* `cargo clippy -j 2 -p larry-kb -p larry-mcp -p larry-codemode --all-targets --no-deps -- -D warnings`
  — clean for all three.
* `node scripts/guardrails/net-trust.mjs` — `net trust: errors: 0` with `larry-kb/src/pdfium.rs` and
  `larry-kb/src/embed.rs` in the tree (both build their agent from `net_trust::agent_config()`).
* `./kb_demo target/kb-sandbox/subject-gate target/kb-sandbox/sources/calculus-vol1.pdf
  target/kb-sandbox/models` — exit 0, the transcript in §12: 1,391 chunks, `gate 2547 spans in chunks,
  0 refused there`, 343 crops, 140 problem files, `anchors.json` with 4 targets, then `unchanged true`
  on the second ingest.
* `cargo check -p larry-mcp --examples` — green (the orchestrator's gate for the shared
  `tools/mod.rs` / `Cargo.toml` edits).
* `examples/source_smoke.rs` drives the MCP tools end to end over Streamable HTTP, exit 0
  (`target/kb-sandbox/logs/source-smoke4.log`):

```text
before indexing   isError=true · nothing is indexed for `calculus` yet
ingest            job job_1 in 42 ms · 0.4 s extracting · 33 s formulas · 121 s structure
                  · 174 s done, 1,391 chunks
search            §3.6 p. 290 · §3.6 p. 295 · §3.6 p. 292   ("Calculus Volume 1 §…")
guard             problem committed; 2 of 3 hits withheld=true (they repeat its solution)
code mode         {"kb": {"provider": "larry-kb"}, "hits": ["§3.6, p. 290", "§3.6, p. 295"]}
```

* `examples/extract_probe.rs` reproduces §2.3/§4 without the store.
* No `#[test]`s (repo rule); largest file `store.rs` at 764 lines, under the 800 cap.

## 14. Cost, risks, and what is unverified

* **Cost.** Per 875-page textbook: exclude the covers/front matter → ~6 k chunks, 256-d int8 → 1.5 MB of
  vectors, ~9 MB SQLite with the FTS index and the Markdown text, ~0.2 MB of figure crops at 300 dpi
  each (a book with 585 figures ≈ 60–120 MB of PNGs — the largest item, and optional).
* **Extraction regressions are real and were hit.** Two of them cost this spike a debugging cycle each:
  (1) `extract_pages_markdown_mem` re-tiers headings *per page*, so `#### 3.6 | The Chain Rule` arrives as
  `#` on one page and `####` on another — never trust the hash count, classify by the book's numbering
  (`structure::canonical_level`); (2) pdf-inspector promotes formula lines and bare exercise numbers to
  H5 headings (`##### 3.34⎛ 3 ⎞4 Find the derivative…`), which, taken as sections, turned every citation
  under them into "§Solution". Both are fixed in the spike; both will recur on other publishers, so the
  structure layer needs a per-source "did this look sane" check (sections numbered, monotonic pages,
  ≥ 90 % of chunks under a numbered section).
* **The LaTeX is unspaced inside formulas.** pdf-inspector emits `\int^x\sin tdt` — right characters,
  no word gaps. Cheap fix, not done: insert `\,` wherever two adjacent glyph runs are more than ~0.18 em
  apart.
* **Formula region splits.** A display that mixes prose and math can split into two regions, one
  starting mid-formula. The gate now refuses those fragments; extending the region (§4.1) is the real
  fix and is partly done.
* **Floating superscripts/limits** (`∫^x`) come out where the book sets them beside the operator.
* **Formula coverage.** pdf-inspector rebuilds one-line formulas from math-font glyphs; it does not
  rebuild fractions, radicals, matrices or multi-line displays. Anything it cannot do must fall to the
  crop, and a crop is not searchable — so a query like "quotient rule fraction" will hit the *text*
  around the display, not the display itself. Dense retrieval on the chunk text partly covers this.
* **Answer-key pairing is approximate.** Answers are keyed `(chapter, number)` from the running "Answer
  Key" pages, and the book reuses numbers across sections, so 154 of 999 exercises get *an* answer and
  some are the wrong one (`e6-39` got the answer to 41). Production must key `(chapter, section, number)`
  and read the key's own headings; until then a `book` answer needs the agent's spot-check.
* **Three replacement bugs found while making the gate hold**, all fixed, all worth knowing about
  because they will recur on another publisher:
  1. **Nesting.** Replacing spans one at a time, in the order the regions were found, let a later span
     find its tokens *inside* an earlier `$…$` and rewrite a piece of it: the page ended up with
     `$$a.$f(x)=(x-4)^2+5$$$`. Replacement is now planned against the untouched page Markdown and the
     page is assembled in one pass; overlapping plans are refused (`another formula on the same line
     covers it`, counted in the report's `math_reasons`).
  2. **Prose deletion.** Extending a display to its whole line is right for a display set on one line and
     catastrophic for a run-on line that pdf-inspector produced by joining a paragraph: it deleted
     **224 k of 1.39 M characters** of the book (chunk count fell 1,411 → 1,371 and exercises 1,117 →
     965, which is how it was caught). A line is now only taken whole when the leftover outside the run
     is at most 24 non-space characters, i.e. a couple of delimiter pieces.
  3. **Prose in `$…$`.** A run of eighteen or more letters is not a formula: it is text whose word gaps
     the extractor lost (`Wecanfindaformulafor(g\circ f)(x)intwodifferentways`). That passes a
     brace-balance check and reads worse than the plain sentence, so it is one more refusal reason.
* **Coverage is the price of precision, and it is steep.** Of 11,965 regions found on Calculus Vol 1,
  the gate accepts what the numbers in §4.2 say; the rest keep their plain Markdown (still searchable,
  still quotable) or their figure crop. A learner never sees a malformed formula, and they also do not
  see ~70 % of the formulas as LaTeX. The next lever is not a looser gate but a better region detector
  (or the ONNX recognizer in §3.3, which reads the crop and does not depend on glyph runs at all).
* **One gate rejection out of 13,070 regions** is what a text-based book looks like; on a scanned book the
  gate (`invisible`, `unmapped`, `non_math_fonts`) would refuse most regions, so the crop path and,
  eventually, the OCR path matter far more there than here.
* **Unverified here.** OCR (pdf-inspector `ocr`, PP-OCRv6 Small, ONNX Runtime) was not built or run; ONNX
  formula recognition was not run; EPUB/HTML/Markdown ingestion was not written; the folio offset comes
  from text heuristics, not `/PageLabels`; the second book (University Physics Vol 1) was not ingested.
* **Licensing.** pdf-inspector MIT, lopdf MIT, rusqlite MIT, model2vec-rs MIT, potion-base-8M MIT,
  firecrawl-pdfium MIT/Apache-2.0, PDFium BSD-3-Clause (binary from `bblanchon/pdfium-binaries`, pinned
  `chromium/7988`, `pdfium-linux-x64.tgz` 3,675,602 B, sha256 `7358c15e…`, `libpdfium.so` 7,668,864 B —
  the checksum matched the pin in `firecrawl-pdfium`'s `pdfium.lock.json`), ONNX Runtime MIT (not
  downloaded here). Our own crate AGPL-3.0-only. Add a THIRD_PARTY_NOTICES row for pdf-inspector,
  firecrawl-pdfium and the model when this lands.
* **PDFium stays optional, and its download is now in this crate** (`crates/larry-kb/src/pdfium.rs`):
  release `chromium/7988`, asset `pdfium-linux-x64.tgz` (3,675,602 B), sha256 `7358c15e…`, member
  `lib/libpdfium.so`, gunzipped with `flate2` and walked out of the ustar archive with 40 lines rather
  than a `tar` dependency (the lockfile is shared by eight workers; `tar` is not in it). `Renderer::open(None)`
  returns `Ok(None)` when nothing is installed, so a fresh machine ingests text, formulas, exercises and
  anchors with no crops; the crops appear on the next ingest after the download. `Sources::start` passes
  `PDFIUM_LIB_PATH` when the app manages the download itself, and `ensure(dir)` installs the pinned one.
* **Every byte that crosses the network goes through `net-trust`.** The model download
  (`embed::download`) and the PDFium download (`pdfium::fetch`) both build their agent from
  `net_trust::agent_config()`, so they trust the compiled-in roots plus the operating system's store;
  `node scripts/guardrails/net-trust.mjs` reports `errors: 0` for `larry-kb` and `larry-mcp`. The
  guardrail flags `ureq::get`, `Agent::config_builder` and `RootCerts::` by name, so an unguarded request
  fails the build check rather than shipping.

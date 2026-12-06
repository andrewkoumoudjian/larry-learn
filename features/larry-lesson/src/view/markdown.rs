//! A markdown document in the panel's own column: the app's one renderer, at the pane's width.
//!
//! `curriculum/subject-curriculum.md`, `progress.md` and the sources catalog are markdown the
//! learner wrote or the curriculum designer wrote, so the panel draws them the way the files
//! viewer and the question dock do — `rune_kit::Markdown` with `opencode_ui::style::markdown_style`
//! and `opencode_ui::palette::kit` (`features/files/src/markdown.rs`,
//! `features/larry-ask/src/view.rs`) — rather than parsing anything itself.

use opencode_ui::palette::{Pal, kit};
use opencode_ui::style::{markdown_style, readable};
use rune::El;
use rune_kit::Markdown;

/// A document's blocks, laid out in `width`, in the panel's body ink.
pub fn prose(p: &Pal, src: &str, width: f32) -> El {
    let style = markdown_style(p, p.text, width)
        .math_scale(opencode_ui::scroller::device_scale())
        .paragraph_margin(0.0, 10.0);
    readable(
        p,
        Markdown::new(src)
            .style(style)
            .wrap_anywhere(true)
            .build(kit(p)),
    )
}

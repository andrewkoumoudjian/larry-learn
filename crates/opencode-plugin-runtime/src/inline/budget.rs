//! The budget one inline script lives in (`docs/larry/VIZ.md` §4).
//!
//! Every limit is checked and reported with the number it went over and the limit itself: a script
//! that asks for too much is a check error its author can fix, never a queue that drops the rest.

/// The limits one inline script is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Most bytes of source.
    pub source: usize,
    /// Most nodes one render may build.
    pub nodes: usize,
    /// Most sliders.
    pub sliders: usize,
    /// Most canvases and plots together.
    pub figures: usize,
    /// Most samples the host computes for one `fn` series.
    pub samples: usize,
}

/// The budget `docs/larry/VIZ.md` §4 sets.
pub const BUDGET: Budget = Budget { source: 12 * 1024, nodes: 400, sliders: 4, figures: 3, samples: 512 };

impl Budget {
    /// Why `bytes` of source is over budget, if it is.
    pub fn source_over(&self, bytes: usize) -> Option<String> {
        (bytes > self.source).then(|| format!("{bytes} bytes of source (limit {})", self.source))
    }

    /// Why `counts` is over budget, if it is: the first limit it broke.
    pub fn over(&self, counts: Counts) -> Option<String> {
        if counts.nodes > self.nodes {
            return Some(format!("{} nodes (limit {})", counts.nodes, self.nodes));
        }
        if counts.sliders > self.sliders {
            return Some(format!("{} sliders (limit {})", counts.sliders, self.sliders));
        }
        if counts.figures > self.figures {
            return Some(format!("{} canvases and plots (limit {})", counts.figures, self.figures));
        }
        None
    }
}

/// What one render built, counted as the script asked for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Elements the script built through `@rune/ui`.
    pub nodes: usize,
    /// `ui.slider` elements.
    pub sliders: usize,
    /// `ui.canvas` and `ui.plot` elements.
    pub figures: usize,
}

impl Counts {
    /// Counts one node named `kind`, as the script called it.
    pub fn add(&mut self, kind: &str) {
        self.nodes += 1;
        match kind {
            "slider" => self.sliders += 1,
            "canvas" | "plot" => self.figures += 1,
            _ => {}
        }
    }
}

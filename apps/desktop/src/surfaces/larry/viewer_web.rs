//! The source viewer's browser half: there is no reader in a page (`viewer.rs`), so nothing opens
//! here and a source opens in the files viewer.

use std::path::Path;

use larry_core::SourceTarget;
use larry_core::annotations::Annotation;
use opencode_kernel::Slot;
use opencode_ui::palette::Pal;
use rune::Tx;

use crate::App;

/// The provider's namespace, as the strip keys its tab.
pub(crate) const PLUGIN: &str = "larry-sources";

/// Nothing: no reader is kept.
#[derive(Default)]
pub struct Surface;

pub(crate) static SURFACE: Slot<Surface> = Slot::new();

pub(crate) fn setup(_s: &mut App, _waker: rune::Waker) {}

/// No worker runs in a page.
pub(crate) fn wake() {}

pub(crate) fn open(_s: &mut App, _session: &str, _path: &Path, _target: &SourceTarget) -> bool {
    false
}

pub(crate) fn open_annotation(_s: &mut App, _session: &str, _path: &Path, _annotation: &Annotation) {}

pub(crate) fn tabs(_s: &App, _open_ids: &[String]) -> Vec<crate::panels::PanelTabDesc> {
    Vec::new()
}

pub(crate) fn view(_s: &App, _p: &Pal, _ctx: &crate::panels::PanelViewCtx<'_>) -> rune::El {
    rune::el()
}

pub(crate) fn poll(_s: &mut App, _tx: &mut Tx) -> bool {
    false
}

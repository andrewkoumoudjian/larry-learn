//! Shared OpenCode UI design-system foundation: palettes and themes (`palette`, `themes`),
//! typography and layout style tokens (`style`), dialog sizing (`dialog`), the keyboard focus
//! ring (`focus`), scroll containers (`scroller`), rolling odometers (`odometer`), bottom sheets (`sheet`), popovers (`popover`),
//! provider marks (`provider_mark`), shortcut keymap (`keymap`), Larry's own mark (`larry_mark`),
//! reusable controls (`widgets`),
//! file/review panel chrome (`panel_chrome`), popup/context menus (`popup`), and toast
//! notifications (`toast`) for Rune apps (`apps/desktop`, `apps/web`, `features/*`, and other
//! embedder apps).

#![forbid(unsafe_code)]

pub mod dialog;
pub mod drum;
pub mod focus;
pub mod inline;
pub mod keycap;
pub mod keymap;
pub mod larry_mark;
pub mod level_meter;
pub mod model_paint;
pub mod odometer;
pub mod palette;
pub mod panel_chrome;
pub mod plan_list;
pub mod popover;
pub mod popup;
pub mod prompt_history;
pub mod provider_mark;
pub mod readability;
pub mod roll;
pub mod scroller;
pub mod sheet;
pub mod style;
pub mod tab;
pub mod theme_swatch;
pub mod themes;
pub mod toast;
pub mod tooltip;
pub mod video_overlay;
pub mod widgets;

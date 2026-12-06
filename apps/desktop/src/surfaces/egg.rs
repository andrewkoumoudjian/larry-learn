//! Desktop host adapter for `opencode-feature-egg` (`features/egg`).
//!
//! When built without `--features egg` (the default Larry Learn build), `opencode-feature-egg`
//! is evicted from the build and this module provides zero-sized pass-through stubs so scheduler
//! ordering edges (`appearance.poll` after `egg.poll`) and draft layout stay intact.

#[cfg(feature = "egg")]
mod enabled {
    pub use opencode_feature_egg::*;

    use opencode_kernel::{CommandEntry, Feature, KernelBuilder, Slot};

    use crate::{App, Route};

    pub(crate) static EGG: Slot<Egg> = Slot::new();

    impl opencode_feature_egg::EggHost for App {
        fn egg(&self) -> &Egg {
            // Untracked: egg frames step and draw without the view running; `egg::poll` says when
            // the view must rebuild.
            self.kernel.slots.untracked(&EGG)
        }

        fn egg_mut(&mut self) -> &mut Egg {
            self.kernel.slots.get_mut(&EGG)
        }

        fn is_draft_route(&self) -> bool {
            matches!(&*self.route, Route::Draft(_))
        }

        fn interface_sounds(&self) -> bool {
            self.settings.sounds.interface
        }

        fn focus_composer(&mut self) {
            self.composer.focused = true;
        }
    }

    /// Kernel feature registration for the new-session Easter egg.
    pub struct EggFeature;

    impl Feature<App> for EggFeature {
        fn id(&self) -> &'static str {
            "feature.egg"
        }

        fn register(&self, builder: &mut KernelBuilder<App>) {
            builder.register_slot(&EGG);
            // Larry Learn: no startup Easter egg over the draft page (docs/larry/PRUNE.md §1 row 27,
            // B2). The slot stays: `shell/view/mod.rs` and `shell/view/draft.rs` read it.
            if !cfg!(feature = "larry") {
                builder.add_command(
                    CommandEntry::from_key(
                        "egg.play",
                        opencode_i18n::key!("rune.egg.play"),
                        crate::commands::order::EGG_PLAY,
                        |s, tx| run_play_command(s, tx),
                    )
                    .when(|s| can_play_command(s)),
                );
                builder.add_visibility("egg.visibility", |s, shown, tx| visibility(s, shown, tx));
            }
            // The system stays registered either way: `appearance.poll` orders itself after it
            // (`kernel.rs`), and the kernel rejects a schedule that names a missing system.
            builder.schedule(crate::tick::stage::INGEST_LOCAL, "egg.poll", |s, now, tx| {
                if cfg!(feature = "larry") {
                    return false;
                }
                poll(s, now, tx)
            });
        }
    }
}

#[cfg(not(feature = "egg"))]
mod stub {
    use opencode_kernel::{Feature, KernelBuilder, Slot};
    use rune::El;

    use crate::App;
    use crate::palette::Pal;

    #[derive(Default)]
    pub struct Egg {
        pub live: Option<()>,
    }

    pub(crate) static EGG: Slot<Egg> = Slot::new();

    pub mod view {
        use super::{App, El, Pal};

        pub fn composer_part(_s: &App, el: El) -> El {
            el
        }

        pub fn composer_wrap(_s: &App, el: El) -> El {
            el
        }

        pub fn front(_s: &App) -> Option<El> {
            None
        }

        pub fn under(_s: &App) -> Option<Option<El>> {
            None
        }

        pub fn over(_s: &App, _p: &Pal) -> Option<El> {
            None
        }
    }

    pub mod gpu {
        use rune::compose::Frame;

        use crate::App;

        #[derive(Default)]
        pub struct EggGpu;

        impl EggGpu {
            pub fn draws_own(&self) -> bool {
                false
            }

            pub fn prepare(&mut self, _f: &mut Frame<'_, App>) -> bool {
                false
            }

            pub fn draw(
                &mut self,
                _pass: &mut rune::wgpu::RenderPass<'_>,
                _site: &rune::render::EffectSite<'_>,
                _queue: &rune::wgpu::Queue,
                _device: &rune::wgpu::Device,
            ) {
            }

            pub fn animating(&self) -> bool {
                false
            }
        }

        pub fn is_mark(_mark: u32) -> bool {
            false
        }
    }

    pub struct EggFeature;

    impl Feature<App> for EggFeature {
        fn id(&self) -> &'static str {
            "feature.egg"
        }

        fn register(&self, builder: &mut KernelBuilder<App>) {
            builder.register_slot(&EGG);
            // Keeps `appearance.poll`'s `.after("egg.poll")` edge resolved.
            builder.schedule(crate::tick::stage::INGEST_LOCAL, "egg.poll", |_, _, _| false);
        }
    }
}

#[cfg(feature = "egg")]
pub use enabled::*;
#[cfg(not(feature = "egg"))]
pub use stub::*;

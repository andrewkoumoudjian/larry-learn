//! The window's frame: Rune's own, with what the app paints into effect slots at their places in
//! it. Office pages (`office::compositor`), the new-session Easter egg (`egg::gpu`) and Larry's PDF
//! reader (`larry_reader`) each own their marks. A frame with none on screen is exactly Rune's
//! default frame.

use rune::compose::Frame;

use crate::App;

#[derive(Default)]
pub struct AppCompositor {
    #[cfg(feature = "office")]
    office: crate::office::OfficeCompositor,
    egg: crate::egg::gpu::EggGpu,
    #[cfg(not(target_arch = "wasm32"))]
    reader: larry_reader::ReaderGpu,
}

impl rune::Compositor<App> for AppCompositor {
    fn draws_own(&self) -> bool {
        #[cfg(feature = "office")]
        if self.office.draws_own() {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.reader.draws_own() {
            return true;
        }
        self.egg.draws_own()
    }

    fn render(&mut self, f: &mut Frame<'_, App>) {
        #[cfg(feature = "office")]
        let office = self.office.prepare(f);
        #[cfg(not(feature = "office"))]
        let office = false;
        let egg = self.egg.prepare(f);
        #[cfg(not(target_arch = "wasm32"))]
        let reader = cfg!(feature = "larry") && self.reader.prepare(f, crate::surfaces::larry::viewer::cell);
        #[cfg(target_arch = "wasm32")]
        let reader = false;
        if !office && !egg && !reader {
            return f.draw_ui();
        }
        let clear = f.rt.clear_color();
        f.ui.prepare(f.device, f.queue, &mut f.rt.text.atlas, &f.rt.instances, f.size);
        let (queue, device) = (f.queue, f.device);
        #[cfg(feature = "office")]
        let pages = &mut self.office;
        let egg = &mut self.egg;
        #[cfg(not(target_arch = "wasm32"))]
        let reader = &mut self.reader;
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            #[cfg(not(target_arch = "wasm32"))]
            if larry_reader::is_mark(site.mark) {
                return reader.draw(pass, site, queue, device);
            }
            if crate::egg::gpu::is_mark(site.mark) {
                egg.draw(pass, site, queue, device);
            } else {
                #[cfg(feature = "office")]
                pages.draw(pass, site, queue, device);
            }
        });
    }

    fn animating(&self) -> bool {
        #[cfg(feature = "office")]
        if self.office.animating() {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.reader.animating() {
            return true;
        }
        self.egg.animating()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn release_gpu(&mut self) {
        self.reader.release();
    }
}

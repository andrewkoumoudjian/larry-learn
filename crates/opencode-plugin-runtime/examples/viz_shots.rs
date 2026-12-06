//! The figure primitives `ui.canvas`, `ui.plot` and `ui.slider` (contract 1.20), rendered from one
//! plugin story in both themes:
//!
//! ```sh
//! env -u LD_LIBRARY_PATH -u LD_PRELOAD VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/intel_icd.json \
//!   CARGO_TARGET_DIR=$PWD/target/larry-ui \
//!   cargo run -q -p opencode-plugin-runtime --example viz_shots --profile dev-fast
//! ```
//!
//! writes `target/larry-shots/viz-nodes-dark.png` and `viz-nodes-light.png`: a plot of sin x with
//! its derivative and a marker on the peak, a canvas of three vectors tip to tail with the
//! resultant dashed, and a slider. The story is the real thing — one CommonJS PsychoScript module
//! rendered through a script with the app's node set and the host's sampler — so the pictures are
//! of what a ```` ```viz ```` fence draws, not of an `El` written by hand.

use std::rc::Rc;
use std::time::Duration;

use opencode_plugin_runtime::ui_nodes;
use opencode_plugin_runtime::viz;
use opencode_ui::palette::{Pal, pal};
use rune::render::{Gpu, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime, TextStyle, col};
use rune_psychoscript::{Script, ScriptOptions, Sources};

const OUT: &str = "target/larry-shots";
const SIZE: (u32, u32) = (680, 600);
const SCALE: f32 = 2.0;

/// The story: a plot, a canvas and a slider, in the order a reply would stack them.
const STORY: &str = r#"
const ui = require("@rune/ui");

let phase = 1.5708;

module.exports = {
    render(view) {
        return ui.col({ gap: 18, w: "full" }, [
            ui.plot({
                x: [0, 6],
                y: [-1.2, 1.2],
                ticks: 5,
                xLabel: "x",
                yLabel: "f(x)",
                series: [
                    { kind: "fn", fn: (x) => Math.sin(x + phase - 1.5708), stroke: "ink", width: 1.5 },
                    { kind: "fn", fn: (x) => Math.cos(x + phase - 1.5708), stroke: "weak", width: 1.25, dash: [4, 3] },
                    { kind: "marker", at: [phase, Math.sin(phase)], label: "f = 1, f\u2032 = 0" }
                ]
            }),
            ui.canvas({
                viewBox: [0.5, 0.62, 7.9, 3.3],
                yUp: true,
                shapes: [
                    { kind: "arrow", from: [1, 1], to: [6.3, 1.7], stroke: "weak", width: 1, dash: [4, 3] },
                    { kind: "arrow", from: [1, 1], to: [3.5, 2.4], stroke: "ink", width: 1.25 },
                    { kind: "label", at: [3.5, 2.4], text: "v\u2081", anchor: "start", align: "top", stroke: "ink" },
                    { kind: "arrow", from: [3.5, 2.4], to: [5.1, 2.9], stroke: "ink", width: 1.25 },
                    { kind: "label", at: [5.1, 2.9], text: "v\u2082", anchor: "middle", align: "bottom", stroke: "ink" },
                    { kind: "arrow", from: [5.1, 2.9], to: [6.3, 1.7], stroke: "ink", width: 1.25 },
                    { kind: "label", at: [6.4, 1.82], text: "v\u2083", anchor: "start", align: "middle", stroke: "ink" },
                    { kind: "circle", at: [1, 1], r: 0.07, fill: "ink" },
                    { kind: "label", at: [1, 0.9], text: "O", anchor: "middle", align: "top", stroke: "ink" },
                    { kind: "rect", at: [0.72, 2.88], size: [0.36, 0.16], fill: "grid" },
                    { kind: "label", at: [1.22, 2.96], text: "v\u2081 + v\u2082 + v\u2083", anchor: "start", align: "middle", stroke: "weak" }
                ]
            }),
            ui.slider({
                value: phase,
                min: 0,
                max: 6,
                step: 0.1,
                label: "Phase",
                format: "{v} rad",
                onChange: (event) => { phase = event.value; }
            })
        ]);
    }
};
"#;

/// What the view draws: one script, and the palette it draws in.
struct Story {
    script: Script,
    pal: Pal,
}

fn story() -> Script {
    let mut sources = Sources::new();
    sources.insert("init.js", STORY.to_owned());
    let mut options = ScriptOptions::new()
        .with_ui(true)
        .strict_props(true)
        .time_limit(Duration::from_millis(250))
        .palette(Rc::new(opencode_plugin_runtime::theme::palette))
        .text(TextStyle::new(13.0, 440.0), [440.0, 530.0, 600.0, 700.0])
        .setup(viz::install);
    for node in ui_nodes::base_nodes::<Story>(|_: &str| None::<rune::Chord>, |_: &str| None::<rune::Chord>) {
        options = options.node(node);
    }
    Script::with_options("viz-story", sources, options)
}

fn view(story: &Story, _: &mut Cx<Story>) -> El {
    let card = story.script.render_uncached::<Story>("render", story.pal.dark).max_w(600.0);
    col().w_full().h_full().px(24.0).pt(20.0).fill(story.pal.bg_base).child(card)
}

fn main() {
    for font in rune_theme_opencode::FONTS {
        rune::text::add_font(*font);
    }
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
    let target = Offscreen::new(&gpu.device, (SIZE.0 as f32 * SCALE) as u32, (SIZE.1 as f32 * SCALE) as u32);
    for dark in [false, true] {
        let script = story();
        if let Some(error) = script.error() {
            println!("{error:?}");
            return;
        }
        let mut rt = Runtime::new(Story { script, pal: *pal(dark) }, view, (w, h), Env::new(dark, SCALE));
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let name = if dark { "viz-nodes-dark.png" } else { "viz-nodes-light.png" };
        let path = std::path::Path::new(OUT).join(name);
        match write_png(&path, target.width, target.height, &rgba) {
            Ok(()) => println!("{}", path.display()),
            Err(e) => println!("{name}: failed: {e}"),
        }
    }
}

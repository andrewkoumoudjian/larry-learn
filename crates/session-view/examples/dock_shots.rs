//! The permission dock as one PNG, drawn by Rune's offscreen renderer (the one the other Larry
//! surfaces' shot examples use; `--snap` cannot be used because `examples/read_only.rs` asks for
//! the Metal backend, and this host has none).
//!
//! `CARGO_TARGET_DIR=target/larry-ui cargo run --profile dev-fast -p session-view --example dock_shots`
//!
//! Two shots: the dock waiting on a request whose agent offered `allow_once` and `reject_once`,
//! so it draws two buttons rather than its three (`docs/larry/BACKEND_SEAM.md` §3.4); and the
//! agent picker over a configOptions-only answer, with no `availableModes` at all (§7).

use std::path::Path;

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
use rune::{Cx, El, Env, Runtime};

use session_view::story::{self, Host};

/// Where the shots land.
const SHOTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/larry-shots");
/// Device pixels per point: a HiDPI window.
const SCALE: f32 = 2.0;
/// The window these frames are laid out for, in points.
const SIZE: (f32, f32) = (900.0, 560.0);
/// Frames drawn before the still: the first commits the view, the rest settle layout and the
/// dock's entrance.
const FRAMES: usize = 6;

/// One still per scene: its file name, and what it puts on screen.
type Shot = (&'static str, fn(&mut Host));
const SHOT_LIST: [Shot; 2] = [
    ("wp-d-permission-2-options", story::open_permission),
    ("wp-d-agent-picker-config-options", story::open_agent_picker),
];

fn view(s: &Host, cx: &mut Cx<Host>) -> El {
    story::view(s, cx)
}

fn main() {
    for font in rune_theme_opencode::FONTS {
        rune::text::add_font(*font);
    }
    if let Err(error) = std::fs::create_dir_all(SHOTS) {
        eprintln!("dock_shots: {SHOTS}: {error}");
        return;
    }
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (w, h) = ((SIZE.0 * SCALE) as u32, (SIZE.1 * SCALE) as u32);
    for (name, scene) in SHOT_LIST {
        let mut host = Host::default();
        scene(&mut host);
        let mut rt = Runtime::new(host, view, SIZE, Env::new(true, SCALE));
        for _ in 0..FRAMES {
            rt.frame(0.0);
        }
        let target = Offscreen::new(&gpu.device, w, h);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let path = Path::new(SHOTS).join(format!("{name}.png"));
        match write_png(&path, w, h, &rgba) {
            Ok(()) => println!("{}", path.display()),
            Err(error) => eprintln!("{}: {error}", path.display()),
        }
    }
}

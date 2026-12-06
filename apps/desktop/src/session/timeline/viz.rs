//! Live visuals in the timeline: the app's `VizHost` over `opencode_plugin_runtime::inline`, and the
//! two replies that show one (`docs/larry/VIZ.md` §3).
//!
//! `--scene viz` puts a working visual in the fixture session; `--scene viz-fail` one whose module
//! throws, as a learner meets it (the reason, and the source shut); `--scene viz-fail-open` the same
//! card with the source open, which is what one click away looks like.

use std::rc::Rc;

use opencode_kit::model::{Assistant, Message, Part};
use opencode_plugin_runtime::inline::{self, InlineScript};
use rune::{El, Tx};
use session_view::viz::{VizError, VizHost, VizScript, Vizzes};

use crate::App;

thread_local! {
    /// The host a window draws its ```` ```viz ```` fences through. A script is an `Rc` of this
    /// thread's VM, so the host lives on the thread that draws the timeline that owns it.
    static HOST: Rc<Host> = Rc::new(Host::default());
    /// Set by a scene that wants the source view open from the first frame. Learners get it shut.
    static SOURCES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The active subject directory, so ```` ```viz <name> ```` fences load saved visuals from
    /// `<subject>/artifacts/viz/<name>.js`.
    static SUBJECT_DIR: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Points the viz host at the active subject directory so saved visuals resolve from disk.
#[cfg_attr(not(feature = "larry"), allow(dead_code))]
pub(crate) fn set_subject(dir: Option<std::path::PathBuf>) {
    SUBJECT_DIR.with(|slot| *slot.borrow_mut() = dir);
}

/// [`TimelineHost::viz`](session_view::TimelineHost::viz): one clone of the window's host per fence,
/// per frame.
pub fn host() -> Rc<dyn VizHost> {
    HOST.with(|host| -> Rc<dyn VizHost> { host.clone() })
}

/// The app's script host for a reply's fences.
#[derive(Default)]
struct Host {
    vizzes: Vizzes,
}

impl VizHost for Host {
    fn compile(&self, source: &str) -> Result<Box<dyn VizScript>, Vec<VizError>> {
        // Compiled for `App`, so a slider's `onChange` runs on the window that drew it.
        InlineScript::compile_for::<App>(source)
            .map(|script| Box::new(Visual(script)) as Box<dyn VizScript>)
            .map_err(errors)
    }

    fn saved(&self, name: &str) -> Option<String> {
        let dir = SUBJECT_DIR.with(|slot| slot.borrow().clone())?;
        let trimmed = name.trim().rsplit(['/', '\\']).next().unwrap_or(name.trim());
        let stem = trimmed.strip_suffix(".js").unwrap_or(trimmed);
        let safe: String = stem
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .collect();
        let safe = safe.trim_matches('-');
        if safe.is_empty() {
            return None;
        }
        let path = dir.join("artifacts").join("viz").join(format!("{safe}.js"));
        std::fs::read_to_string(path).ok()
    }

    fn vizzes(&self) -> &Vizzes {
        &self.vizzes
    }

    fn source_open(&self) -> bool {
        SOURCES.with(|open| open.get())
    }
}

/// The compiler's errors, as the timeline draws them.
fn errors(errors: Vec<inline::InlineError>) -> Vec<VizError> {
    errors.into_iter().map(|e| VizError { line: e.line, message: e.message }).collect()
}

/// One compiled visual.
struct Visual(InlineScript);

impl VizScript for Visual {
    fn render(&self, dark: bool, now: f64) -> El {
        self.0.render(dark, now)
    }

    fn poll(&self, now: f64, tx: &mut Tx) -> bool {
        self.0.poll(now, tx)
    }

    fn error(&self) -> Option<Vec<VizError>> {
        self.0.error().map(errors)
    }
}

// ---------------------------------------------------------------------------------------------
// The scenes

/// The question above both replies.
const ASK: &str = "Why does the sum of two dice peak at 7?";

/// A working visual: how many ways each sum of two six-sided dice comes up, as one `ui.plot` figure
/// (`docs/larry/VIZ.md` §2.1) — the exact counts joined by a line, the seven alone in the accent.
/// No curve is fitted: nothing here draws a shape the dice don't make.
pub const SHAPE: &str = r#"const ui = require("@rune/ui");

// Sums 2..12, and the ways each one comes up out of 36: 1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1.
const WAYS = [1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1];
const POINTS = WAYS.map((ways, i) => [i + 2, ways]);

module.exports = {
  render(view) {
    return ui.plot({
      x: [2, 12],
      y: [0, 6],
      ticks: 7,
      xLabel: "sum of two dice",
      yLabel: "ways",
      series: [
        { kind: "points", points: POINTS, dots: true, stroke: "ink", width: 1.5 },
        { kind: "marker", at: [7, 6], label: "six ways", stroke: "accent" },
      ],
    });
  },
};
"#;

/// A visual whose module throws on its second line.
pub const BROKEN: &str = r#"const ui = require("@rune/ui");

const bars = totals.map((ways) => ways * 12);

module.exports = {
  render(view) {
    return ui.row({ gap: 8 }, bars);
  },
};
"#;

/// The working reply: one paragraph, the visual, one line after it.
pub fn reply() -> String {
    format!(
        "Because 7 is the sum that the most pairs of faces make: six of the thirty-six.\n\n```viz\n{SHAPE}```\n\nSeven is made six ways out of 36.\n"
    )
}

/// The failing reply: the same shape, with a module that never runs.
pub fn broken_reply() -> String {
    format!("Here's the distribution:\n\n```viz\n{BROKEN}```\n")
}

const ASK_ID: &str = "msg_zzviz0";
const REPLY_ID: &str = "msg_zzviz1";

/// Adds the question and a finished reply holding `text` to session `id`.
fn add(app: &mut App, id: &str, text: &str) {
    let Some(t) = app.transcripts.get_mut(id) else { return };
    t.messages.push(Message::User { id: ASK_ID.into(), text: ASK.into() });
    t.messages.push(Message::Assistant(Assistant { id: REPLY_ID.into(), completed: Some(1), parts: vec![Part::Text { text: text.into() }].into(), ..Default::default() }));
}

rune_register::register!(crate::scenes::SCENE_LIST: crate::scenes::Scene = [
    ("viz", |s| {
        crate::open_scene(s);
        s.finish_stream();
        if let crate::Route::Session { id, .. } = (*s.route).clone() {
            add(s, &id, &reply());
        }
    }),
    ("viz-fail", |s| {
        crate::open_scene(s);
        s.finish_stream();
        if let crate::Route::Session { id, .. } = (*s.route).clone() {
            add(s, &id, &broken_reply());
        }
    }),
    ("viz-fail-open", |s| {
        SOURCES.with(|open| open.set(true));
        crate::open_scene(s);
        s.finish_stream();
        if let crate::Route::Session { id, .. } = (*s.route).clone() {
            add(s, &id, &broken_reply());
        }
    }),
]);

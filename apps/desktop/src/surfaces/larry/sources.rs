//! Opening a place in the subject's sources (`larry_core::SourceTarget`, a `larry-src:` link):
//! from a citation in a reply, a question's reference chip, the Curriculum and Sources tabs, or an
//! annotation.
//!
//! A press runs inside the frame's view, with no `Tx`: the target is queued here as plain data and
//! [`drain`] opens it on the next poll, which has one. A Markdown, text or HTML source opens in the
//! side file viewer at its section (`features/files`, `#heading`); a PDF opens in the source viewer
//! (`features/larry-sources`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use larry_core::SourceTarget;
use rune::Tx;

use crate::App;

thread_local! {
    /// The target a press asked for, until the next poll opens it. One slot: a second press in the
    /// same frame replaces the first, as a second click would.
    static QUEUED: RefCell<Option<SourceTarget>> = const { RefCell::new(None) };
}

/// Queues `target` for the next poll.
pub(crate) fn open_source(s: &mut App, target: SourceTarget) {
    QUEUED.with(|queued| *queued.borrow_mut() = Some(target));
    s.kernel.slots.touch(&super::lesson::SURFACE);
}

/// A `larry-src:` link, from a reply or a chip: queued as its target.
pub(crate) fn open_source_link(s: &mut App, link: &str) -> bool {
    let Some(target) = SourceTarget::parse(link) else { return false };
    open_source(s, target);
    true
}

/// `--larry-source <link>`: the lever that opens a source for a shot, once a subject's session is
/// on screen. Nothing in a normal run sets it.
fn lever(s: &mut App) {
    static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ASKED.load(std::sync::atomic::Ordering::Relaxed) || super::lesson::subject_directory(s).is_none() {
        return;
    }
    ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(link) = crate::arg("--larry-source") {
        open_source_link(s, &link);
    }
}

/// Opens the queued target, if any.
pub(crate) fn drain(s: &mut App, tx: &mut Tx) {
    lever(s);
    let Some(target) = QUEUED.with(|queued| queued.borrow_mut().take()) else { return };
    let Some(session) = s.active_session_id().map(str::to_owned) else { return };
    let Some(subject) = super::lesson::subject_directory(s) else { return };
    let Some(path) = resolve(&subject, &target.source) else {
        crate::status_toast::fail(s, "Source not found".to_owned(), target.source.clone());
        return;
    };
    let is_pdf = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    if is_pdf && super::viewer::open(s, &session, &path, &target, tx) {
        return;
    }
    let mut href = path.display().to_string();
    if let Some(section) = &target.section {
        href.push('#');
        href.push_str(&slug(section));
    }
    s.open_link(&session, None, &href, tx);
}

/// The file a source names: a path under `sources/`, else a file there whose stem is the id (the
/// knowledge base's ids are the file's slug), else the course syllabus beside the subject.
fn resolve(subject: &Path, source: &str) -> Option<PathBuf> {
    let sources = subject.join("sources");
    for candidate in [sources.join(source), subject.join(source)] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let wanted = slug(source);
    std::fs::read_dir(&sources).ok()?.flatten().map(|entry| entry.path()).find(|path| {
        path.is_file() && path.file_stem().is_some_and(|stem| slug(&stem.to_string_lossy()) == wanted)
    })
}

/// A heading or id as a link fragment: lower case, words joined by `-` (GitHub's anchors, which
/// the file viewer's `#heading` follows).
fn slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

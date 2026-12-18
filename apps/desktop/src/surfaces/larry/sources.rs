//! Opening a place in the subject's sources (`larry_core::SourceTarget`, a `larry-src:` link):
//! from a citation in a reply, a question's reference chip, the Curriculum and Sources tabs, or an
//! annotation.
//!
//! A press runs inside the frame's view, with no `Tx`: the target is queued here as plain data and
//! [`drain`] opens it on the next poll, which has one. A Markdown, text or HTML source opens in the
//! side file viewer at its section (`features/files`, `#heading`); a PDF opens in the reader, or the
//! reader that is open goes there ([`super::viewer`]).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use larry_core::SourceTarget;
use larry_core::annotations::Annotation;
use rune::Tx;

use crate::App;

/// A place to open.
enum Wanted {
    /// What a link names.
    Link(SourceTarget),
    /// The passage a record marks.
    Marked(Box<Annotation>),
}

thread_local! {
    /// The place a press asked for, until the next poll opens it. One slot: a second press in the
    /// same frame replaces the first, as a second click would.
    static QUEUED: RefCell<Option<Wanted>> = const { RefCell::new(None) };
}

fn queue(s: &mut App, wanted: Wanted) {
    QUEUED.with(|queued| *queued.borrow_mut() = Some(wanted));
    s.kernel.slots.touch(&super::lesson::SURFACE);
}

/// Queues `target` for the next poll.
pub(crate) fn open_source(s: &mut App, target: SourceTarget) {
    queue(s, Wanted::Link(target));
}

/// Queues the passage `annotation` marks.
pub(crate) fn open_annotation(s: &mut App, annotation: &Annotation) {
    queue(s, Wanted::Marked(Box::new(annotation.clone())));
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
    let Some(wanted) = QUEUED.with(|queued| queued.borrow_mut().take()) else { return };
    let target = match &wanted {
        Wanted::Link(target) => target.clone(),
        Wanted::Marked(annotation) => annotation.place(),
    };
    let Some(session) = s.active_session_id().map(str::to_owned) else { return };
    let Some(subject) = super::lesson::subject_directory(s) else { return };
    let Some(path) = resolve(&subject, &target.source) else {
        crate::status_toast::fail(s, "Source not found".to_owned(), target.source.clone());
        return;
    };
    let is_pdf = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    match &wanted {
        Wanted::Marked(annotation) if is_pdf => return super::viewer::open_annotation(s, &session, &path, annotation),
        Wanted::Link(_) if is_pdf && super::viewer::open(s, &session, &path, &target) => return,
        Wanted::Link(_) | Wanted::Marked(_) => {}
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
    find_by_slug(&sources, &wanted, 0)
}

fn find_by_slug(dir: &Path, wanted: &str, depth: usize) -> Option<PathBuf> {
    if depth > 8 {
        return None;
    }
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_file() {
            if path.file_stem().is_some_and(|stem| slug(&stem.to_string_lossy()) == wanted) {
                return Some(path);
            }
        } else if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();
    for sub in dirs {
        if let Some(found) = find_by_slug(&sub, wanted, depth + 1) {
            return Some(found);
        }
    }
    None
}

/// A heading or source stem as a slug: unified with `larry_kb::layout::slug` on native so filenames
/// with dots, parens, or punctuation match KB source ids identically.
pub(super) fn slug(text: &str) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        larry_kb::layout::slug(text)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut out = String::with_capacity(text.len());
        let mut dash = false;
        for ch in text.trim().chars() {
            if ch.is_ascii_alphanumeric() {
                out.push(ch.to_ascii_lowercase());
                dash = false;
            } else if !dash && !out.is_empty() {
                out.push('-');
                dash = true;
            }
        }
        out.trim_end_matches('-').to_owned()
    }
}

//! The one Rune element that shows the reader and forwards its input (as
//! `crates/browser-pane/src/surface.rs` does a browser page's).

use rune::{ClipboardContent, Drag, El, KeyEvent, MagnifyEvent, Phase, PointerButton, PointerEvent, Tx, WheelEvent, el, effect};

use crate::gpu::MARK;
use crate::keys;
use crate::reader::{Access, with};

/// The reader, filling its parent. `dark` is whether the host draws dark, which Darkline follows
/// as it would the system.
pub fn surface<S: 'static>(s: &S, access: Access<S>, dark: bool) -> El {
    let mut look = Default::default();
    with(s, access, |reader| {
        if reader.dark != dark {
            reader.dark = dark;
            reader.bell.ask();
        }
        look = reader.look().clone();
    });
    let page = effect(MARK)
        .key("larry-reader")
        .w_full()
        .h_full()
        .focusable(true)
        .role("document")
        .label(look.title.clone())
        .cursor(look.cursor)
        .pointer_buttons([PointerButton::Middle, PointerButton::Back, PointerButton::Forward])
        .on_pointer_move_local(move |s: &mut S, p: PointerEvent, tx: &mut Tx| {
            with(s, access, |reader| reader.moved([p.x * reader.zoom, p.y * reader.zoom], tx.mods(), tx.clock()));
            tx.live_only();
        })
        .on_hover_change(move |s: &mut S, inside: bool, tx: &mut Tx| {
            if !inside {
                with(s, access, |reader| reader.left(tx.clock()));
            }
            tx.live_only();
        })
        .on_drag(move |s: &mut S, d: &mut Drag, tx: &mut Tx| {
            with(s, access, |reader| {
                let at = [d.x * reader.zoom, d.y * reader.zoom];
                match d.phase {
                    Phase::Down => reader.pressed(at, tx.button(), tx.mods(), tx.clock()),
                    Phase::Move => reader.moved(at, tx.mods(), tx.clock()),
                    Phase::Up if d.cancelled() => reader.cancelled(tx.clock()),
                    Phase::Up => reader.let_go(at, tx.button(), tx.clock()),
                }
            });
            tx.live_only();
        })
        .on_secondary_press_local(move |s: &mut S, p: PointerEvent, tx: &mut Tx| {
            with(s, access, |reader| reader.right_clicked([p.x * reader.zoom, p.y * reader.zoom], tx.mods(), tx.clock()));
            tx.live_only();
        })
        .on_wheel(move |s: &mut S, w: WheelEvent, tx: &mut Tx| {
            let mut unoffered = false;
            with(s, access, |reader| {
                let (x, y) = (w.x * reader.zoom, w.y * reader.zoom);
                unoffered = reader.scrolled(tx.clock());
                reader.rt.wheel_event(w.at(x, y));
            });
            // The bar over the selection goes as the page moves: that is the host's to draw.
            if !unoffered {
                tx.live_only();
            }
            true
        })
        .on_magnify(move |s: &mut S, m: MagnifyEvent, tx: &mut Tx| {
            let mut unoffered = false;
            with(s, access, |reader| {
                let (x, y) = (m.x * reader.zoom, m.y * reader.zoom);
                unoffered = reader.scrolled(tx.clock());
                reader.rt.magnify_event(m.at(x, y));
            });
            if !unoffered {
                tx.live_only();
            }
            true
        })
        .on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
            if keys::is_larrys(ev) {
                return false;
            }
            let (repeat, now) = (tx.key_repeat(), tx.clock());
            if keys::is_paste(ev) {
                // The reader pastes from a clipboard of its own: the window's goes there first.
                let ev = ev.clone();
                tx.read_clipboard(move |s: &mut S, content: &ClipboardContent, tx: &mut Tx| {
                    with(s, access, |reader| {
                        reader.clipboard(content);
                        reader.key(&ev, repeat, tx.clock());
                    });
                    tx.live_only();
                });
            } else {
                with(s, access, |reader| reader.key(ev, repeat, now));
            }
            tx.live_only();
            true
        })
        .on_key_up(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
            with(s, access, |reader| reader.key_up(ev, tx.clock()));
            tx.live_only();
            true
        })
        .on_focus_change(move |s: &mut S, focused: bool, _: &mut Tx| with(s, access, |reader| reader.focused(focused)));
    // The input method's window sits at the caret of the field being typed in. It is what turns
    // the method on, so it is there only while the reader has such a field.
    match look.caret {
        Some([x, y, w, h]) => page.child(el().key("larry-reader-caret").w(w.max(1.0)).h(h).ime_cursor().absolute(x, y)),
        None => page,
    }
}


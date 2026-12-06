//! The new-subject dialog, built as Desktop's rename dialog is
//! (`features/session-menu/src/rename_dialog.rs:227-259`): a 6 pt card on `layer-01`, its title in
//! a 16 pt header, a large field in a 16 pt body, and a ghost Cancel beside a contrast Create in
//! a 16 pt footer. `DialogSize::Normal` sizes it; nothing here does.

use opencode_ui::dialog::DialogSize;
use opencode_ui::palette::{Elevate as _, Pal, kit};
use opencode_ui::style::H2;
use opencode_ui::widgets::{self, Fit};
use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{ButtonVariant, TextInput};
use rune_theme_opencode::icons as ic;

use crate::host::LibraryHost;
use crate::machine::{Dialog, Event};
use crate::tokens::UI_SMALL;

/// The dialog over the page, when one is open.
pub(crate) fn overlay<H: LibraryHost + 'static>(host: &H, p: &Pal, view: [f32; 2]) -> Vec<El> {
    let state = host.state();
    let Dialog::NewSubject(fields) = state.dialog() else {
        return Vec::new();
    };
    let k = kit(p);
    let title = "New subject".to_owned();
    let mut input = TextInput::new(host.title_edit())
        .large()
        .width(None)
        .placeholder("e.g. MATH 251 Linear Algebra")
        .label(title.clone())
        .on_edit(|s: &mut H| s.title_edit_mut())
        .on_submit(|s: &mut H, _: &mut Tx| {
            s.post(Event::CreateSubject {
                title: s.title_edit().text.trim().to_owned(),
                folder: s.folder_edit().text.trim().to_owned(),
            });
        });
    if fields.error.is_some() {
        input = input.invalid(true);
    }
    let cancel = widgets::button("Cancel", ButtonVariant::Ghost)
        .on_press_tx(|s: &mut H, _: &mut Tx| s.post(Event::CancelNewSubject))
        .build(k)
        .key("larry-cancel");
    let create = widgets::button("Create subject", ButtonVariant::Contrast)
        .icon(&ic::PLUS)
        .on_press_tx(|s: &mut H, _: &mut Tx| {
            s.post(Event::CreateSubject {
                title: s.title_edit().text.trim().to_owned(),
                folder: s.folder_edit().text.trim().to_owned(),
            });
        })
        .build(k)
        .key("larry-create");
    let card = col()
        .key("larry-new-subject-dialog")
        .role("dialog")
        .label_static("New subject")
        .radius(6.0)
        .fill(p.layer1)
        .elevate(p.overlay)
        .clip_soft(0.0)
        .modal_tx(true, |s: &mut H, _: &mut Tx| {
            s.post(Event::CancelNewSubject)
        })
        .child(
            row()
                .key("larry-dialog-header")
                .w_full()
                .padding(16.0)
                .child(text(title).font(H2).color(p.text)),
        )
        .child(
            col()
                .key("larry-dialog-body")
                .w_full()
                .px(16.0)
                .gap(6.0)
                .child(text("Name".to_owned()).font(UI_SMALL).color(p.muted))
                .child(input.build(k).key("larry-title")),
        )
        .child(
            col()
                .key("larry-dialog-folder")
                .w_full()
                .px(16.0)
                .pt(12.0)
                .gap(6.0)
                .child(text("Course folder".to_owned()).font(UI_SMALL).color(p.muted))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            TextInput::new(host.folder_edit())
                                .width(None)
                                .placeholder("Optional: your notes, textbooks, past exams")
                                .label("Course folder".to_owned())
                                .on_edit(|s: &mut H| s.folder_edit_mut())
                                .build(k)
                                .key("larry-folder")
                                .grow(1.0),
                        )
                        .child(
                            widgets::button("Choose…", ButtonVariant::Ghost)
                                .on_press_tx(|s: &mut H, tx: &mut Tx| s.choose_folder(tx))
                                .build(k)
                                .key("larry-folder-choose"),
                        ),
                ),
        )
        .child(
            col()
                .key("larry-dialog-agent")
                .w_full()
                .px(16.0)
                .pt(12.0)
                .gap(6.0)
                .child(text("Tutor".to_owned()).font(UI_SMALL).color(p.muted))
                .child(crate::agents::picker::<H>(
                    "larry-agent",
                    p,
                    &host.agents(),
                    fields.agent.clone().or_else(|| host.subject_agent(None)).as_deref(),
                    |agent| Event::PickAgent { agent },
                )),
        )
        .child(
            col()
                .key("larry-dialog-hint")
                .w_full()
                .px(16.0)
                .pt(8.0)
                .child(
                    text(fields.error.clone().unwrap_or_else(|| {
                        "One class or project. The tutor reads the course folder and picks out the textbook, notes and past exams itself.".to_owned()
                    }))
                    .font(UI_SMALL)
                    .color(if fields.error.is_some() {
                        p.danger
                    } else {
                        p.faint
                    })
                    .wrap(),
                ),
        )
        .child(
            row()
                .key("larry-dialog-footer")
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .child(spacer())
                .child(cancel)
                .child(create),
        );
    widgets::sized_modal(
        "larry-new-subject",
        p,
        DialogSize::Normal,
        Fit::Content,
        view,
        card,
    )
}

//! The command catalog only browses executable descriptors and status.

use ::x_agent::capabilities::{self, Availability};
use ::x_agent::quick::{self, Target};
use rune::{El, Key, KeyEvent, Mods, TextEdit, Tx, col, row, text};

use super::{ButtonKind, DESCRIPTION, Paint, Ui, button, section_label, tr};

#[derive(Default)]
pub(in crate::rune_ui::agent) struct State {
    pub(super) page: usize,
    selection: Option<Selection>,
}

struct Selection {
    id: &'static str,
    availability: Availability,
}

fn find(ui: &mut Ui, query: &str) {
    ui.agent.quick_query = TextEdit::new(query);
    ui.agent.quick_catalog = State::default();
}

pub(super) fn open(ui: &mut Ui, id: &'static str) {
    if let Some(entry) = capabilities::by_id(id) {
        ui.agent.quick_catalog.selection = Some(Selection {
            id,
            availability: entry.availability(),
        });
    }
}

pub(super) fn submit(ui: &mut Ui, _: &mut Tx) {
    if ui.agent.quick_catalog.selection.is_none()
        && let Some(page) =
            quick::catalog_page(&ui.agent.quick_query.text, ui.agent.quick_catalog.page)
        && page.total == 1
        && let Some(hit) = page.hits.first()
        && let Target::CatalogCommand(id) = hit.target
    {
        open(ui, id);
    }
}

pub(super) fn key(ui: &mut Ui, event: &KeyEvent, _: &mut Tx) -> bool {
    event.key == Key::Escape && ui.agent.quick_catalog.selection.take().is_some()
}

fn browse_button(
    p: Paint,
    key: &str,
    label: &str,
    press: impl Fn(&mut Ui, &mut Tx) + Clone + 'static,
) -> El {
    button(p, key, label, ButtonKind::Secondary, press.clone()).on_key(
        move |ui: &mut Ui, event, tx| {
            if event.key != Key::Enter || event.mods != Mods::default() {
                return false;
            }
            if !tx.key_repeat() {
                press(ui, tx);
            }
            true
        },
    )
}

pub(super) fn switch_button(p: Paint, showing_catalog: bool) -> El {
    browse_button(
        p,
        "quick-catalog-toggle",
        if showing_catalog {
            tr("Back to Quick")
        } else {
            tr("Browse commands")
        },
        move |ui: &mut Ui, _| find(ui, if showing_catalog { "" } else { "command " }),
    )
}

pub(super) fn view(p: Paint, state: &State, query: &str) -> Option<El> {
    if !quick::is_catalog_query(query) {
        return None;
    }
    let mut content = col().key("quick-catalog").gap(8.0).child(section_label(
        p,
        "quick-catalog-title",
        tr("Command catalog"),
    ));
    if let Some(selection) = &state.selection
        && let Some(entry) = capabilities::by_id(selection.id)
    {
        let id = selection.id;
        return Some(
            content
                .child(
                    text(entry.detail_with(&selection.availability))
                        .key("quick-catalog-detail")
                        .font(DESCRIPTION)
                        .color(p.text())
                        .wrap(),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(browse_button(
                            p,
                            "quick-catalog-results",
                            tr("Back to results"),
                            |ui: &mut Ui, _| ui.agent.quick_catalog.selection = None,
                        ))
                        .child(browse_button(
                            p,
                            "quick-catalog-refresh",
                            tr("Refresh availability"),
                            move |ui: &mut Ui, _| open(ui, id),
                        )),
                ),
        );
    }

    let page = quick::catalog_page(query, state.page)?;
    if page.total == 0 {
        return Some(
            content.child(
                text(tr("No registered commands match this search"))
                    .key("quick-catalog-empty")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            ),
        );
    }

    let shown = page.hits.len();
    for hit in page.hits {
        let (key, label, target) = match hit.target {
            Target::CatalogCategory(name) => (name, tr("Browse"), Target::CatalogCategory(name)),
            Target::CatalogCommand(id) => (id, tr("Read"), Target::CatalogCommand(id)),
            _ => continue,
        };
        content = content.child(
            row()
                .key(format!("catalog-row-{key}"))
                .gap(10.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(3.0)
                        .child(
                            text(hit.title)
                                .font(p.k.ty.small_medium)
                                .color(p.text())
                                .wrap(),
                        )
                        .child(text(hit.detail).font(DESCRIPTION).color(p.muted()).wrap()),
                )
                .child(browse_button(
                    p,
                    &format!("catalog-read-{key}"),
                    label,
                    move |ui: &mut Ui, _| match target {
                        Target::CatalogCategory(name) => {
                            find(ui, &format!("command category:{name} "))
                        }
                        Target::CatalogCommand(id) => open(ui, id),
                        _ => {}
                    },
                )),
        );
    }
    if page.last > 0 {
        let mut controls = row().key("quick-catalog-pages").gap(8.0).center_y().child(
            text(format!(
                "{}–{} of {}",
                page.first + 1,
                page.first + shown,
                page.total
            ))
            .key("quick-catalog-range")
            .font(DESCRIPTION)
            .color(p.muted()),
        );
        if page.index > 0 {
            controls = controls.child(browse_button(
                p,
                "quick-catalog-previous",
                tr("Previous"),
                move |ui: &mut Ui, _| ui.agent.quick_catalog.page = page.index - 1,
            ));
        }
        if page.index < page.last {
            controls = controls.child(browse_button(
                p,
                "quick-catalog-next",
                tr("Next"),
                move |ui: &mut Ui, _| ui.agent.quick_catalog.page = page.index + 1,
            ));
        }
        content = content.child(controls);
    }
    Some(content)
}

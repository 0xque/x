use rune::text::TextSystem;
use rune::{Cx, Env, Ime, Key, KeyEvent, Mods, Runtime};

use super::*;

pub(in crate::rune_ui) fn catalog_runtime(
    dark: bool,
    size: (f32, f32),
    scale: f32,
    detail: bool,
) -> Runtime<Ui> {
    let mut state = Ui::with(
        crate::app_settings::AppSettings::default(),
        crate::rune_ui::Service::Fixture(Vec::new()),
    );
    if detail {
        state.agent.quick_query = rune::TextEdit::new("command timer.inbox");
        catalog::open(&mut state, "timer.inbox");
    }
    let mut runtime = crate::rune_ui::offscreen::runtime(
        state,
        |ui, cx: &mut Cx<Ui>| {
            let p = Paint::new(cx.system_dark(), cx.env().scale);
            col()
                .key("root")
                .w_full()
                .h_full()
                .padding(24.0)
                .fill(p.k.c.bg_base)
                .child(view(p, ui))
        },
        size,
        Env::new(dark, scale),
        TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    runtime.settle_all();
    runtime.frame(0.0);
    runtime
}

fn press(rt: &mut Runtime<Ui>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.settle_all();
    rt.frame(0.0);
}

fn tab_to(rt: &mut Runtime<Ui>, predicate: impl Fn(&str) -> bool) {
    assert!((0..24).any(|_| {
        press(rt, Key::Tab);
        rt.elements()
            .iter()
            .any(|element| element.focused && predicate(&element.path))
    }));
}

#[test]
fn browse_pages_support_keyboard_navigation_without_an_action() {
    let mut pointer = catalog_runtime(false, (680.0, 920.0), 1.0, false);
    let (x, y) = pointer.find("quick-catalog-toggle").unwrap();
    pointer.pointer_down(x, y);
    pointer.pointer_up(x, y);
    pointer.settle_all();
    pointer.frame(0.0);
    assert!(pointer.find("quick-catalog-title").is_some());
    assert_eq!(pointer.state.agent.quick_query.text, "command ");
    assert!(pointer.state.agent.snapshot.is_none());
    assert!(pointer.state.agent.input.text.is_empty());

    let mut rt = catalog_runtime(false, (680.0, 920.0), 1.0, false);
    tab_to(&mut rt, |path| path.ends_with("/quick-catalog-toggle"));
    press(&mut rt, Key::Enter);
    assert!(rt.find("quick-catalog-title").is_some());
    assert_eq!(
        rt.state.agent.quick_query.text,
        pointer.state.agent.quick_query.text
    );
    assert!(rt.find("catalog-read-Applications").is_some());
    assert!(rt.find("catalog-read-System").is_none());
    tab_to(&mut rt, |path| path.ends_with("/quick-catalog-next"));
    press(&mut rt, Key::Enter);
    assert!(rt.find("catalog-read-System").is_some());
    tab_to(&mut rt, |path| path.ends_with("/catalog-read-System"));
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.agent.quick_query.text, "command category:System ");
    assert!(rt.find("quick-catalog-detail").is_none());
    assert!(rt.state.agent.snapshot.is_none());
    assert!(rt.state.agent.input.text.is_empty());
}

#[test]
fn keyboard_details_stay_read_only_and_clear_on_escape_or_query_edit() {
    let mut rt = catalog_runtime(true, (620.0, 700.0), 1.0, false);
    tab_to(&mut rt, |path| {
        path.contains("/quick-search/") && path.ends_with("/input")
    });
    rt.ime(Ime::Commit("command timer.inbox".into()));
    rt.frame(0.0);
    assert!(rt.find("catalog-read-timer.inbox").is_some());
    press(&mut rt, Key::Enter);
    assert!(rt.find("quick-catalog-detail").is_some());
    let visible = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect::<Vec<_>>();
    assert!(visible.iter().any(|text| text.contains("Runtime check needed") && text.contains("explicit approval")));
    assert!(rt.find("quick-catalog-refresh").is_some());
    assert!(rt.find("catalog-read-timer.inbox").is_none());
    press(&mut rt, Key::Escape);
    assert!(rt.find("quick-catalog-detail").is_none());
    assert!(rt.find("catalog-read-timer.inbox").is_some());
    press(&mut rt, Key::Enter);
    assert!(rt.find("quick-catalog-detail").is_some());
    rt.ime(Ime::Commit(" missing-item-xyz".into()));
    rt.frame(0.0);
    assert!(rt.find("quick-catalog-detail").is_none());
    assert!(rt.find("quick-catalog-empty").is_some());
    assert!(rt.state.agent.snapshot.is_none());
    assert!(rt.state.agent.input.text.is_empty());
}

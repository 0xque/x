use super::*;

pub(super) fn make_floating(window: &mut WinInfo) {
    window.floating = Some(true);
    window.fullscreen = Some(false);
    window.geometry = Some(Geometry {
        workspace_id: 20,
        area: Rect {
            x: -1024,
            y: 20,
            width: 1024,
            height: 720,
        },
        rect: Rect {
            x: -480,
            y: 400,
            width: 320,
            height: 240,
        },
    });
}

#[test]
fn resize_clamps_position_inside_the_original_workspace_and_undo_restores_exact_geometry() {
    let (mut controller, fake) = setup();
    make_floating(&mut fake.0.lock().unwrap().wins[0]);
    let start = fake.windows().unwrap()[0].geometry.unwrap();
    let resize = p("resize this window to 800 by 600").unwrap();
    let approved = controller.prepare_window(&resize).unwrap();
    assert!(
        controller
            .run_with_target(&resize, Some(&approved))
            .unwrap()
            .undoable
    );
    let resized = fake.windows().unwrap()[0].geometry.unwrap();
    assert_eq!(
        resized.rect,
        Rect {
            x: -800,
            y: 140,
            width: 800,
            height: 600
        }
    );
    let centered = ask(&mut controller, "center this window").unwrap();
    assert!(centered.undoable);
    assert!(!ask(&mut controller, "center this window").unwrap().undoable);
    ask(&mut controller, "undo").unwrap();
    assert_eq!(fake.windows().unwrap()[0].geometry, Some(resized));
    ask(&mut controller, "undo").unwrap();
    assert_eq!(fake.windows().unwrap()[0].geometry, Some(start));
}

#[test]
fn geometry_refuses_stale_review_oversize_or_a_tiled_window_before_dispatch() {
    let (mut controller, fake) = setup();
    let center = p("center this window").unwrap();
    assert!(matches!(
        controller.run(&center),
        Err(WmError::Unsupported(_))
    ));
    make_floating(&mut fake.0.lock().unwrap().wins[0]);
    let approved = controller.prepare_window(&center).unwrap();
    fake.0.lock().unwrap().wins[0]
        .geometry
        .as_mut()
        .unwrap()
        .rect
        .x -= 1;
    assert!(matches!(
        controller.run_with_target(&center, Some(&approved)),
        Err(WmError::NotFound(_))
    ));
    assert!(matches!(
        ask(&mut controller, "resize this window to 800 by 800"),
        Err(WmError::Unsupported(_))
    ));
    assert!(fake.0.lock().unwrap().log.is_empty());
    assert!(p("resize this window to 0 by 600").is_none());
    assert!(p("resize this window to 800x600 then close firefox").is_none());
}

#[test]
fn geometry_requires_readback_and_undo_refuses_a_changed_workspace_identity() {
    let (mut controller, fake) = setup();
    make_floating(&mut fake.0.lock().unwrap().wins[0]);
    fake.0.lock().unwrap().inert = true;
    assert!(matches!(
        ask(&mut controller, "center this window"),
        Err(WmError::Unverified(_))
    ));
    assert!(matches!(
        ask(&mut controller, "undo"),
        Err(WmError::NothingToUndo)
    ));
    fake.0.lock().unwrap().inert = false;
    ask(&mut controller, "center this window").unwrap();
    fake.0.lock().unwrap().wins[0]
        .geometry
        .as_mut()
        .unwrap()
        .workspace_id += 1;
    assert!(matches!(
        ask(&mut controller, "undo"),
        Err(WmError::StaleUndo(_))
    ));
    assert_eq!(fake.0.lock().unwrap().log.len(), 2);
}

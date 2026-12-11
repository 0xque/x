use super::*;

#[test]
fn floating_refuses_a_reviewed_window_whose_mode_or_workspace_changed() {
    for change_mode in [true, false] {
        let (mut controller, fake) = setup();
        let request = p("float this window").unwrap();
        let reviewed = controller.prepare_window(&request).unwrap();
        {
            let mut state = fake.0.lock().unwrap();
            let window = &mut state.wins[0];
            if change_mode {
                window.floating = Some(true);
            } else {
                window.workspace = 3;
                window.place = Place::N(3);
            }
        }
        assert!(matches!(
            controller.run_with_target(&request, Some(&reviewed)),
            Err(WmError::NotFound(_))
        ));
        assert!(fake.0.lock().unwrap().log.is_empty());
    }
}

#[test]
fn floating_requires_readback_and_preserves_noop_and_unsupported_behavior() {
    let (mut controller, fake) = setup();
    let tile = p("tile this window").unwrap();
    assert!(!controller.run(&tile).unwrap().undoable);
    assert!(fake.0.lock().unwrap().log.is_empty());

    let float = p("float this window").unwrap();
    fake.0.lock().unwrap().wins[0].floating = None;
    assert!(matches!(
        controller.run(&float),
        Err(WmError::Unsupported(_))
    ));
    assert!(fake.0.lock().unwrap().log.is_empty());
    {
        let mut state = fake.0.lock().unwrap();
        state.wins[0].floating = Some(false);
        state.inert = true;
    }
    assert!(matches!(
        controller.run(&float),
        Err(WmError::Unverified(_))
    ));
    assert!(matches!(
        ask(&mut controller, "undo"),
        Err(WmError::NothingToUndo)
    ));
    assert_eq!(fake.0.lock().unwrap().log.len(), 1);
}

#[test]
fn stop_during_floating_preflight_prevents_mutation() {
    let (mut controller, fake) = setup();
    let request = p("float this window").unwrap();
    let reviewed = controller.prepare_window(&request).unwrap();
    let stop = crate::cancellation::Cancellation::default();
    fake.0.lock().unwrap().stop_on_floating_preflight = Some(stop.clone());
    assert!(matches!(
        controller.run_with_target_scoped(&request, Some(&reviewed), &stop),
        Err(WmError::Unverified(_))
    ));
    assert!(fake.0.lock().unwrap().log.is_empty());
}

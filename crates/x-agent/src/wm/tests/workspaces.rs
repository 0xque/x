use super::*;

#[test]
fn return_uses_the_last_verified_x_switch_and_records_its_own_undo() {
    let (mut controller, fake) = setup();
    assert!(matches!(
        ask(&mut controller, "return to last workspace"),
        Err(WmError::NotFound(_))
    ));
    assert!(fake.0.lock().unwrap().log.is_empty());

    assert!(
        ask(&mut controller, "switch to workspace 3")
            .unwrap()
            .undoable
    );
    assert!(
        !ask(&mut controller, "switch to workspace 3")
            .unwrap()
            .undoable
    );
    assert!(
        ask(&mut controller, "return to last workspace")
            .unwrap()
            .undoable
    );
    assert_eq!(fake.workspace().unwrap(), 1);
    ask(&mut controller, "undo").unwrap();
    assert_eq!(fake.workspace().unwrap(), 3);
    assert_eq!(
        fake.0.lock().unwrap().log,
        [Cmd::Workspace(3), Cmd::Workspace(1), Cmd::Workspace(3)]
    );
}

#[test]
fn return_and_undo_do_not_override_a_stale_active_workspace() {
    let (mut controller, fake) = setup();
    ask(&mut controller, "switch to workspace 3").unwrap();
    fake.0.lock().unwrap().ws = 2;
    assert!(matches!(
        ask(&mut controller, "go back to the last workspace"),
        Err(WmError::NotFound(_))
    ));
    assert!(matches!(
        ask(&mut controller, "undo"),
        Err(WmError::StaleUndo(_))
    ));
    assert_eq!(fake.0.lock().unwrap().log, [Cmd::Workspace(3)]);
}

#[test]
fn unavailable_unverified_and_expired_switches_create_no_return() {
    let (mut controller, fake) = setup();
    {
        let mut state = fake.0.lock().unwrap();
        state.caps.retain(|cap| *cap != Cap::SwitchWorkspace);
    }
    assert!(matches!(
        ask(&mut controller, "return to last workspace"),
        Err(WmError::Unsupported(_))
    ));
    assert!(fake.0.lock().unwrap().log.is_empty());
    {
        let mut state = fake.0.lock().unwrap();
        state.caps.push(Cap::SwitchWorkspace);
        state.inert = true;
    }
    assert!(matches!(
        ask(&mut controller, "switch to workspace 3"),
        Err(WmError::Unverified(_))
    ));
    assert!(matches!(
        ask(&mut controller, "return to last workspace"),
        Err(WmError::NotFound(_))
    ));
    fake.0.lock().unwrap().inert = false;
    ask(&mut controller, "switch to workspace 3").unwrap();
    controller.history.back_mut().unwrap().0 -= UNDO_TTL + Duration::from_secs(1);
    assert!(matches!(
        ask(&mut controller, "return to last workspace"),
        Err(WmError::NotFound(_))
    ));
    assert_eq!(
        fake.0.lock().unwrap().log,
        [Cmd::Workspace(3), Cmd::Workspace(3)]
    );
}

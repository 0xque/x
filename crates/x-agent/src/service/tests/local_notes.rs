use super::*;

fn configured(path: &Path) -> (Service, Arc<FakeLauncher>) {
    let (mut service, _, launcher) = rig();
    service.configure_note_storage(path.to_path_buf());
    (service, launcher)
}

fn approve(service: &Service, text: &str) -> Snapshot {
    let task = service.plan_spoken(text, Mode::Actions).unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    service.approve(task.id).unwrap();
    wait_for(service, |snapshot| !snapshot.phase.is_busy())
}

fn read_result(snapshot: &Snapshot) -> &str {
    assert_eq!(snapshot.action_outcome, Some(ActionCompletion::Observed));
    let execution = snapshot.task.as_ref().unwrap().steps[0]
        .execution
        .as_ref()
        .unwrap();
    assert_eq!(
        execution.evidence,
        Some(tools::EffectEvidence::LocalNoteObservation)
    );
    &execution.message
}

#[test]
fn reviewed_local_notes_create_append_list_read_and_survive_restart() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("notes");
    let (service, launcher) = configured(&path);
    service.set_trust_actions(true);
    let create = service
        .plan_spoken(
            r#"create note named "Tea" with text "Use **fixture leaves** and then wait""#,
            Mode::Actions,
        )
        .unwrap();
    assert_eq!(create.phase, Phase::AwaitingApproval);
    assert_eq!(create.text, "Review local note text");
    assert_eq!(
        create.steps[0].detail,
        "Use **fixture leaves** and then wait"
    );
    assert_eq!(
        create.steps[0].request.as_ref().unwrap().capability,
        "notes.create"
    );
    service.approve_if_automatic(create.id).unwrap();
    assert!(!path.exists());
    service.approve(create.id).unwrap();
    assert_eq!(
        wait_for(&service, |snapshot| !snapshot.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );

    let duplicate = approve(
        &service,
        r#"create note named "TEA" with text "No overwrite""#,
    );
    assert_eq!(duplicate.phase, Phase::Failed);
    let append = approve(
        &service,
        r#"append to note named "tea" with text "- Get a spare cup""#,
    );
    assert_eq!(append.action_outcome, Some(ActionCompletion::Confirmed));
    let list = approve(&service, "list local notes");
    assert_eq!(read_result(&list), "Tea · revision 2");
    assert!(launcher.launched.lock().unwrap().is_empty());
    drop(service);

    let (restarted, launcher) = configured(&path);
    let read = approve(&restarted, r#"read note named "Tea""#);
    assert_eq!(
        read_result(&read),
        "# Tea\n\nUse **fixture leaves** and then wait\n\n- Get a spare cup"
    );
    assert!(
        read.events
            .iter()
            .all(|event| !event.text.contains("fixture leaves"))
    );
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn an_old_note_revision_cannot_clear_a_new_edit_or_be_read_as_current() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("notes");
    let (first, _) = configured(&path);
    let (second, _) = configured(&path);
    let (third, _) = configured(&path);
    approve(
        &first,
        r#"create note named "Fixture" with text "Original""#,
    );
    let stale_append = first
        .plan_spoken(
            r#"append to note named "Fixture" with text "Old review""#,
            Mode::Actions,
        )
        .unwrap();
    let stale_read = second
        .plan_spoken(r#"read note named "Fixture""#, Mode::Actions)
        .unwrap();
    assert!(stale_append.steps[0].title.contains("revision 1"));
    assert!(stale_read.steps[0].title.contains("revision 1"));
    let winner = approve(
        &third,
        r#"append to note named "Fixture" with text "New revision""#,
    );
    assert_eq!(winner.action_outcome, Some(ActionCompletion::Confirmed));
    first.approve(stale_append.id).unwrap();
    second.approve(stale_read.id).unwrap();
    for service in [&first, &second] {
        let done = wait_for(service, |snapshot| !snapshot.phase.is_busy());
        assert_eq!(done.phase, Phase::Failed);
        assert!(
            done.task
                .unwrap()
                .error
                .unwrap()
                .contains("reviewed note changed")
        );
    }
    let read = approve(&third, r#"read note named "Fixture""#);
    assert_eq!(read_result(&read), "# Fixture\n\nOriginal\n\nNew revision");
}

#[test]
fn note_intents_stay_private_and_discard_writes_nothing() {
    struct NoModel;
    impl Planner for NoModel {
        fn plan(&self, _text: &str, _smart: bool) -> Result<tools::Reply, String> {
            panic!("private note intent was sent to a planner")
        }
        fn name(&self) -> String {
            "fixture".into()
        }
    }

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("notes");
    let (service, launcher) = configured(&path);
    service.set_planner(Some(Arc::new(NoModel)));
    for phrase in [
        r#"create note named "private fixture" with text "missing quote"#,
        r#"open Firefox then create note named "private fixture" with text "payload""#,
        r#"append to note named "../Secret" with text "fixture""#,
        r#"create note named "local note" with text ""#,
    ] {
        assert!(!service.needs_model(phrase));
        assert!(service.plan_smart(phrase).is_err(), "{phrase}");
        assert!(crate::quick::search(phrase, std::iter::empty()).is_empty());
    }
    let phrase = r#"create note named "Fixture" with text "Privately held""#;
    assert!(service.preview_ambient_command(phrase).unwrap().is_none());
    assert!(service.plan(phrase, Mode::Work).is_err());
    assert!(
        tools::parse_plan_json(r#"{"steps":[{"kind":"notes","command":{"operation":"list"}}]}"#)
            .is_err()
    );

    let review = service.plan_spoken(phrase, Mode::Actions).unwrap();
    assert_eq!(review.steps[0].detail, "Privately held");
    service.cancel_foreground_task(review.id).unwrap();
    assert!(service.approve(review.id).is_err());
    assert!(service.snapshot(0).task.unwrap().steps[0].detail.is_empty());
    assert!(!path.exists());
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn reviewed_rename_preserves_the_note_and_rejects_stale_or_occupied_titles() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("notes");
    let (first, launcher) = configured(&path);
    let (second, _) = configured(&path);
    approve(&first, r#"create note named "Tea" with text "**Leaves**""#);
    let stale = first
        .plan_spoken(r#"rename note named "Tea" to "Checklist""#, Mode::Actions)
        .unwrap();
    assert_eq!(
        stale.steps[0].title,
        r#"Rename local note "Tea" to "Checklist" · revision 1"#
    );
    assert_eq!(
        stale.steps[0].request.as_ref().unwrap().capability,
        "notes.rename"
    );
    approve(&second, r#"append to note named "Tea" with text "- Mug""#);
    first.approve(stale.id).unwrap();
    assert_eq!(
        wait_for(&first, |snapshot| !snapshot.phase.is_busy()).phase,
        Phase::Failed
    );

    let occupied = first
        .plan_spoken(r#"rename note named "Tea" to "Checklist""#, Mode::Actions)
        .unwrap();
    approve(
        &second,
        r#"create note named "CHECKLIST" with text "Independent""#,
    );
    first.approve(occupied.id).unwrap();
    let failure = wait_for(&first, |snapshot| !snapshot.phase.is_busy());
    assert!(
        failure
            .task
            .unwrap()
            .error
            .unwrap()
            .contains("already exists")
    );
    assert!(launcher.launched.lock().unwrap().is_empty());

    first.set_trust_actions(true);
    let fresh = first
        .plan_spoken(r#"rename note named "Tea" to "Tea plans""#, Mode::Actions)
        .unwrap();
    first.approve_if_automatic(fresh.id).unwrap();
    assert_eq!(first.snapshot(0).phase, Phase::AwaitingApproval);
    first.approve(fresh.id).unwrap();
    assert_eq!(
        wait_for(&first, |snapshot| !snapshot.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    drop(first);
    let (restarted, _) = configured(&path);
    let read = approve(&restarted, r#"read note named "Tea plans""#);
    assert_eq!(read_result(&read), "# Tea plans\n\n**Leaves**\n\n- Mug");
    assert!(
        restarted
            .plan_spoken(r#"read note named "Tea""#, Mode::Actions)
            .is_err()
    );
    let list = approve(&restarted, "list local notes");
    assert_eq!(
        read_result(&list),
        "CHECKLIST · revision 1\nTea plans · revision 3"
    );
}

#[test]
fn a_reused_title_cannot_redirect_a_reviewed_note_write() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("notes");
    let (first, _) = configured(&path);
    let (second, _) = configured(&path);
    approve(&first, r#"create note named "Tea" with text "Original""#);
    let queued = first
        .plan_spoken(
            r#"append to note named "Tea" with text "Do not apply""#,
            Mode::Actions,
        )
        .unwrap();
    assert_eq!(queued.phase, Phase::AwaitingApproval);
    assert_eq!(
        approve(&second, r#"rename note named "Tea" to "Tea archive""#).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    assert_eq!(
        approve(
            &second,
            r#"create note named "Tea" with text "Replacement""#
        )
        .action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    first.approve(queued.id).unwrap();
    let done = wait_for(&first, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(done.phase, Phase::Failed);
    assert!(
        done.task
            .unwrap()
            .error
            .unwrap()
            .contains("reviewed note changed")
    );
    assert_eq!(
        read_result(&approve(&second, r#"read note named "Tea archive""#)),
        "# Tea archive\n\nOriginal"
    );
    assert_eq!(
        read_result(&approve(&second, r#"read note named "Tea""#)),
        "# Tea\n\nReplacement"
    );
}

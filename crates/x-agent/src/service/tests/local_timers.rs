use super::*;

fn configured(path: &Path) -> (Service, Arc<FakeLauncher>) {
    let (mut service, _, launcher) = rig();
    service.configure_timer_storage(path.to_path_buf());
    (service, launcher)
}

fn complete(service: &Service, text: &str) -> Snapshot {
    let task = service.plan(text, Mode::Actions).unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    service.approve(task.id).unwrap();
    wait_for_within(service, Duration::from_secs(5), |snapshot| {
        !snapshot.phase.is_busy()
    })
}

fn listing(service: &Service) -> String {
    let task = complete(service, "list timers");
    assert_eq!(task.action_outcome, Some(ActionCompletion::Observed));
    task.task.unwrap().steps[0]
        .execution
        .as_ref()
        .unwrap()
        .message
        .clone()
}

#[test]
fn named_timer_start_list_and_cancel_survive_service_restart() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("timers");
    let (service, launcher) = configured(&path);
    service.set_trust_actions(true);
    let start = service
        .plan_spoken("start a timer named Tea Break for 5 minutes", Mode::Actions)
        .unwrap();
    assert_eq!(start.phase, Phase::AwaitingApproval);
    service.approve_if_automatic(start.id).unwrap();
    assert!(!path.exists());
    service.approve(start.id).unwrap();
    let done = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(done.action_outcome, Some(ActionCompletion::Confirmed));
    assert!(launcher.launched.lock().unwrap().is_empty());
    drop(service);

    let (service, _) = configured(&path);
    assert!(listing(&service).contains("Tea Break"));
    let duplicate = complete(&service, "start a timer named tea break for 10 minutes");
    assert_eq!(duplicate.phase, Phase::Failed);
    assert!(
        duplicate
            .task
            .unwrap()
            .error
            .unwrap()
            .contains("already running")
    );
    assert_eq!(listing(&service).matches("Tea Break").count(), 1);
    let cancelled = complete(&service, "cancel timer tea break");
    assert_eq!(cancelled.action_outcome, Some(ActionCompletion::Confirmed));
    drop(service);

    let (restarted, _) = configured(&path);
    assert_eq!(listing(&restarted), "No local timers");
    assert_eq!(restarted.poll_timer_expiry().unwrap(), 0);
}

#[test]
fn approval_cannot_cancel_a_new_timer_using_the_same_name() {
    let temp = tempfile::tempdir().unwrap();
    let (service, _) = configured(&temp.path().join("timers"));
    complete(&service, "start a timer named tea for 5 minutes");
    let reviewed = service
        .plan_spoken("cancel timer tea", Mode::Actions)
        .unwrap();
    let store = service.timer_store().unwrap();
    let original = store
        .running_id("tea", crate::timers::now_ms().unwrap())
        .unwrap();
    store.cancel(original, &Cancellation::default()).unwrap();
    store.start("tea", 120, &Cancellation::default()).unwrap();
    let replacement = store
        .running_id("tea", crate::timers::now_ms().unwrap())
        .unwrap();
    assert_ne!(original, replacement);

    service.approve(reviewed.id).unwrap();
    let result = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(result.phase, Phase::Failed);
    assert_eq!(
        store
            .running_id("tea", crate::timers::now_ms().unwrap())
            .unwrap(),
        replacement
    );
}

#[test]
fn an_actual_deadline_elapsed_during_restart_is_reported_once() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("timers");
    let (service, _) = configured(&path);
    assert_eq!(
        complete(&service, "start a timer named Private Label for 1 second").action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    drop(service);
    thread::sleep(Duration::from_millis(1050));

    let (service, _) = configured(&path);
    assert_eq!(service.poll_timer_expiry().unwrap(), 1);
    assert_eq!(service.poll_timer_expiry().unwrap(), 0);
    let events = service.snapshot(0).events;
    assert_eq!(events.len(), 1);
    assert!(events[0].text.contains("elapsed"));
    assert!(!events[0].text.contains("Private Label"));
    assert_eq!(listing(&service), "Private Label · elapsed");
    assert_eq!(
        complete(&service, "start a timer named Private Label for 2 hours").action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    drop(service);

    let (restarted, _) = configured(&path);
    assert_eq!(restarted.poll_timer_expiry().unwrap(), 0);
    let list = listing(&restarted);
    assert!(list.contains("left"));
    assert!(list.contains("elapsed"));
}

#[test]
fn timer_intents_are_private_standalone_and_never_deserialized_as_model_actions() {
    struct NoModel;
    impl Planner for NoModel {
        fn plan(&self, _text: &str, _smart: bool) -> Result<tools::Reply, String> {
            panic!("local timer intent reached the remote planner")
        }
        fn name(&self) -> String {
            "fixture".into()
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("timers");
    let (service, launcher) = configured(&path);
    service.set_planner(Some(Arc::new(NoModel)));
    for phrase in [
        "start a timer named My Label for 25 hours",
        "start a timer named My Label for 0 seconds",
        "list timers then open Firefox",
        "open firefox then cancel timer My Label",
    ] {
        assert!(!service.needs_model(phrase));
        assert!(service.plan_smart(phrase).is_err(), "{phrase}");
    }
    assert!(
        service
            .plan("start a timer named My Label for 5 minutes", Mode::Work)
            .unwrap_err()
            .contains("Use Actions mode")
    );
    assert!(
        service
            .preview_ambient_command("list timers")
            .unwrap()
            .is_none()
    );
    assert!(
        tools::parse_plan_json(r#"{"steps":[{"kind":"timer","command":{"operation":"list"}}]}"#)
            .is_err()
    );
    assert!(!path.exists());
    assert!(launcher.launched.lock().unwrap().is_empty());
}

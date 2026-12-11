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
        "mark elapsed timers seen then open Firefox",
        "open firefox then list elapsed timers",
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

#[test]
fn inbox_is_read_only_during_review_and_acknowledges_only_the_reviewed_receipts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("timers");
    let (service, launcher) = configured(&path);
    complete(&service, "start a timer named Tea for 1 second");
    thread::sleep(Duration::from_millis(1050));
    let read = complete(&service, "list elapsed timers");
    assert_eq!(read.action_outcome, Some(ActionCompletion::Observed));
    assert_eq!(service.unseen_timer_count().unwrap(), 1);
    let task = service
        .plan_spoken("mark elapsed timers seen", Mode::Actions)
        .unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    assert_eq!(task.steps[0].detail, "Tea");
    assert!(service.timer_inbox().unwrap().contains("Tea"));
    assert_eq!(service.snapshot(0).task.unwrap().id, task.id);
    assert_eq!(service.unseen_timer_count().unwrap(), 1);

    // Another expiry is neither part of this review nor consumed by approval.
    service
        .timer_store()
        .unwrap()
        .start("Coffee", 1, &Cancellation::default())
        .unwrap();
    thread::sleep(Duration::from_millis(1050));
    service.approve(task.id).unwrap();
    let approved = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(approved.action_outcome, Some(ActionCompletion::Confirmed));
    assert_eq!(service.unseen_timer_count().unwrap(), 1);
    let inbox = service.timer_inbox().unwrap();
    assert!(inbox.contains("Coffee"));
    assert!(!inbox.contains("Tea"));
    assert!(listing(&service).contains("Tea · elapsed, seen"));
    assert_eq!(service.poll_timer_expiry().unwrap(), 1);
    assert_eq!(service.poll_timer_expiry().unwrap(), 0);
    assert!(launcher.launched.lock().unwrap().is_empty());
    service.clear_completed_activity();
    drop(service);

    let (restarted, _) = configured(&path);
    assert_eq!(restarted.unseen_timer_count().unwrap(), 1);
    assert_eq!(restarted.poll_timer_expiry().unwrap(), 0);
    assert!(restarted.timer_inbox().unwrap().contains("Coffee"));
    assert!(!restarted.timer_inbox().unwrap().contains("Tea"));
}

fn schedule_time(deadline_ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(i64::try_from(deadline_ms).unwrap())
        .unwrap()
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

#[test]
fn spoken_reminder_expires_during_restart_and_stays_in_local_inbox() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("timers");
    let (service, launcher) = configured(&path);
    service.set_trust_actions(true);
    let when = (crate::timers::now_ms().unwrap() + 2200).div_ceil(1000) * 1000;
    let text = format!(
        "schedule a reminder named Private Fixture at {}",
        schedule_time(when)
    );
    let schedule = service.plan_spoken(&text, Mode::Actions).unwrap();
    assert_eq!(schedule.phase, Phase::AwaitingApproval);
    assert_eq!(
        schedule.steps[0].request.as_ref().unwrap().capability,
        "reminder.schedule"
    );
    service.approve_if_automatic(schedule.id).unwrap();
    assert!(!path.exists());
    service.approve(schedule.id).unwrap();
    assert_eq!(
        wait_for(&service, |snapshot| !snapshot.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    assert!(launcher.launched.lock().unwrap().is_empty());
    assert!(path.join("reminders.json").is_file());
    assert!(!path.join("timers.json").exists());
    drop(service);

    let left = when.saturating_sub(crate::timers::now_ms().unwrap());
    thread::sleep(Duration::from_millis(left + 35));
    let (service, _) = configured(&path);
    assert_eq!(service.poll_reminder_due().unwrap(), 1);
    assert_eq!(service.poll_reminder_due().unwrap(), 0);
    assert_eq!(service.poll_timer_expiry().unwrap(), 0);
    assert_eq!(service.unseen_reminder_count().unwrap(), 1);
    assert_eq!(service.unseen_timer_count().unwrap(), 0);
    let events = service.snapshot(0).events;
    assert_eq!(events.len(), 1);
    assert!(events[0].text.contains("reminder(s) due"));
    assert!(!events[0].text.contains("Private Fixture"));

    let approval = service
        .plan_spoken("mark due reminders seen", Mode::Actions)
        .unwrap();
    assert!(
        approval.steps[0]
            .detail
            .starts_with("Private Fixture · due ")
    );
    assert!(approval.steps[0].detail.ends_with("UTC"));
    assert!(
        service
            .reminder_inbox()
            .unwrap()
            .contains("Private Fixture")
    );
    assert_eq!(service.snapshot(0).task.unwrap().id, approval.id);
    let store = service.timer_store().unwrap().reminders();
    store
        .schedule(
            "Late Fixture",
            crate::timers::now_ms().unwrap() + 300,
            &Cancellation::default(),
        )
        .unwrap();
    thread::sleep(Duration::from_millis(340));
    service.approve(approval.id).unwrap();
    assert_eq!(
        wait_for(&service, |snapshot| !snapshot.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    let listed = complete(&service, "list reminders").task.unwrap();
    assert!(
        listed.steps[0]
            .execution
            .as_ref()
            .unwrap()
            .message
            .contains("· seen")
    );
    drop(service);

    let (restarted, _) = configured(&path);
    let inbox = restarted.reminder_inbox().unwrap();
    assert!(inbox.contains("Late Fixture"));
    assert!(!inbox.contains("Private Fixture"));
    let due = complete(&restarted, "list due reminders");
    assert_eq!(due.action_outcome, Some(ActionCompletion::Observed));
    assert!(
        due.task.unwrap().steps[0]
            .execution
            .as_ref()
            .unwrap()
            .message
            .contains("Late Fixture")
    );
}

#[test]
fn reschedule_keeps_identity_and_cancellation_refuses_a_changed_deadline() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("timers");
    let (service, _) = configured(&path);
    let first = schedule_time(crate::timers::now_ms().unwrap() + 600_000);
    let second = schedule_time(crate::timers::now_ms().unwrap() + 900_000);
    let third = schedule_time(crate::timers::now_ms().unwrap() + 1_200_000);
    assert_eq!(
        complete(
            &service,
            &format!("schedule a reminder named Tea at {first}")
        )
        .action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    let store = service.timer_store().unwrap().reminders();
    let original = store
        .pending("tea", crate::timers::now_ms().unwrap())
        .unwrap();
    assert_eq!(
        complete(
            &service,
            &format!("schedule a reminder named tea at {second}")
        )
        .phase,
        Phase::Failed
    );
    let update = service
        .plan_spoken(
            &format!("reschedule reminder TEA to {second}"),
            Mode::Actions,
        )
        .unwrap();
    assert!(update.steps[0].title.contains("UTC"));
    assert!(update.steps[0].title.contains(&second));
    service.approve(update.id).unwrap();
    let done = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(done.action_outcome, Some(ActionCompletion::Confirmed));
    let updated = store
        .pending("tea", crate::timers::now_ms().unwrap())
        .unwrap();
    assert_eq!(original.id, updated.id);
    assert_eq!(
        updated.deadline_ms,
        crate::timers::reminder_deadline(&second).unwrap()
    );
    assert!(
        store
            .reschedule(
                &original,
                crate::timers::reminder_deadline(&third).unwrap(),
                &Cancellation::default()
            )
            .is_err()
    );

    let cancel = service
        .plan_spoken("cancel reminder tea", Mode::Actions)
        .unwrap();
    store
        .reschedule(
            &updated,
            crate::timers::reminder_deadline(&third).unwrap(),
            &Cancellation::default(),
        )
        .unwrap();
    service.approve(cancel.id).unwrap();
    assert_eq!(
        wait_for(&service, |snapshot| !snapshot.phase.is_busy()).phase,
        Phase::Failed
    );
    assert_eq!(
        complete(&service, "cancel reminder tea").action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    assert!(
        store
            .pending("tea", crate::timers::now_ms().unwrap())
            .is_err()
    );
}

#[test]
fn invalid_and_compound_reminders_keep_their_contents_local() {
    struct NoModel;
    impl Planner for NoModel {
        fn plan(&self, _text: &str, _smart: bool) -> Result<tools::Reply, String> {
            panic!("local reminder intent reached the remote planner")
        }
        fn name(&self) -> String {
            "fixture".into()
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("timers");
    let (service, launcher) = configured(&path);
    service.set_planner(Some(Arc::new(NoModel)));
    for phrase in [
        "remind me to keep a private fixture tomorrow",
        "schedule a reminder named Fixture at 2027-11-07 01:30",
        "open Firefox then schedule a reminder named \"private payload",
        "open Firefox then list due reminders",
        "open Firefox then snooze reminder Private Fixture until tomorrow",
        "cancel reminder Fixture then open Firefox",
        "schedule a reminder named Fixture at 2000-01-01 12:00 +00:00",
        "schedule a reminder named Fixture at 2090-01-01 12:00 +00:00",
    ] {
        assert!(!service.needs_model(phrase));
        assert!(service.plan_smart(phrase).is_err(), "{phrase}");
    }
    assert!(service.plan("list reminders", Mode::Work).is_err());
    assert!(
        service
            .preview_ambient_command("list due reminders")
            .unwrap()
            .is_none()
    );
    assert!(
        tools::parse_plan_json(
            r#"{"steps":[{"kind":"timer","command":{"operation":"reminder_inbox"}}]}"#
        )
        .is_err()
    );
    assert!(!path.exists());
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn snooze_moves_one_reviewed_receipt_and_it_becomes_due_again_after_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("timers");
    let (service, _) = configured(&path);
    let store = service.timer_store().unwrap().reminders();
    store
        .schedule(
            "Tea",
            crate::timers::now_ms().unwrap() + 300,
            &Cancellation::default(),
        )
        .unwrap();
    thread::sleep(Duration::from_millis(335));
    let original = store
        .unique_due("tea", crate::timers::now_ms().unwrap())
        .unwrap();
    let (another_service, _) = configured(&path);
    let stale_ack = another_service
        .plan_spoken("mark due reminders seen", Mode::Actions)
        .unwrap();

    let until = (crate::timers::now_ms().unwrap() + 2400).div_ceil(1000) * 1000;
    let plan = service
        .plan_spoken(
            &format!("snooze reminder TEA until {}", schedule_time(until)),
            Mode::Actions,
        )
        .unwrap();
    assert_eq!(plan.phase, Phase::AwaitingApproval);
    assert_eq!(
        plan.steps[0].request.as_ref().unwrap().capability,
        "reminder.snooze"
    );
    assert!(plan.steps[0].title.contains("Tea"));
    assert!(plan.steps[0].title.contains(" UTC until "));
    service.approve_if_automatic(plan.id).unwrap();
    assert_eq!(service.unseen_reminder_count().unwrap(), 1);
    service.approve(plan.id).unwrap();
    assert_eq!(
        wait_for(&service, |snapshot| !snapshot.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    let snoozed = store
        .pending("tea", crate::timers::now_ms().unwrap())
        .unwrap();
    assert_eq!(snoozed.id, original.id);
    assert_eq!(snoozed.deadline_ms, until);
    assert_eq!(service.unseen_reminder_count().unwrap(), 0);
    another_service.approve(stale_ack.id).unwrap();
    assert_eq!(
        wait_for(&another_service, |snapshot| !snapshot.phase.is_busy()).phase,
        Phase::Failed
    );
    drop(another_service);
    drop(service);

    let left = until.saturating_sub(crate::timers::now_ms().unwrap());
    thread::sleep(Duration::from_millis(left + 30));
    let (restarted, _) = configured(&path);
    assert_eq!(restarted.poll_reminder_due().unwrap(), 1);
    assert_eq!(restarted.poll_reminder_due().unwrap(), 0);
    assert_eq!(restarted.unseen_reminder_count().unwrap(), 1);
    assert_eq!(
        restarted
            .timer_store()
            .unwrap()
            .reminders()
            .unique_due("Tea", crate::timers::now_ms().unwrap())
            .unwrap()
            .deadline_ms,
        until
    );
}

#[test]
fn snooze_refuses_ambiguous_names_and_a_new_pending_reminder_with_the_same_name() {
    let directory = tempfile::tempdir().unwrap();
    let (service, _) = configured(&directory.path().join("timers"));
    let store = service.timer_store().unwrap().reminders();
    let stop = Cancellation::default();
    let later_ms = crate::timers::now_ms().unwrap() + 900_000;
    let phrase = format!("snooze reminder Tea until {}", schedule_time(later_ms));

    store
        .schedule("Tea", crate::timers::now_ms().unwrap() + 280, &stop)
        .unwrap();
    thread::sleep(Duration::from_millis(315));
    let plan = service.plan_spoken(&phrase, Mode::Actions).unwrap();
    store
        .schedule("tea", crate::timers::now_ms().unwrap() + 1600, &stop)
        .unwrap();
    service.approve(plan.id).unwrap();
    assert_eq!(
        wait_for(&service, |snapshot| !snapshot.phase.is_busy()).phase,
        Phase::Failed
    );
    assert_eq!(service.unseen_reminder_count().unwrap(), 1);
    thread::sleep(Duration::from_millis(1620));
    assert!(
        service
            .plan_spoken(&phrase, Mode::Actions)
            .unwrap_err()
            .contains("More than one")
    );
    assert_eq!(service.unseen_reminder_count().unwrap(), 2);
}

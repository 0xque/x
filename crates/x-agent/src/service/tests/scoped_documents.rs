use super::*;
use std::fs;

const CHECKSUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn fixture() -> (tempfile::TempDir, Service, Arc<FakeLauncher>) {
    let root = tempfile::tempdir().unwrap();
    let (service, _, launcher) = rig();
    let downloads = root.path().join("Downloads/Intake");
    let documents = root.path().join("Documents/Review");
    fs::create_dir_all(&downloads).unwrap();
    fs::create_dir_all(&documents).unwrap();
    fs::write(downloads.join("report.txt"), b"abc").unwrap();
    fs::write(documents.join("copy.txt"), b"abc").unwrap();
    fs::write(documents.join("other.txt"), b"abd").unwrap();
    fs::write(downloads.join(".hidden.txt"), b"unlisted").unwrap();
    fs::write(downloads.join("tool.sh"), b"fixture").unwrap();
    service.set_workflow_dirs(root.path().join("state"), root.path().into());
    (root, service, launcher)
}

fn observation(service: &Service, spoken: &str, capability: &str) -> String {
    let task = service.plan_spoken(spoken, Mode::Actions).unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    let expected = match capability {
        "files.list_documents" | "files.compare_document_folders" => {
            "reads local file names and sizes"
        }
        _ => "reads approved local file bytes",
    };
    assert_eq!(task.steps[0].risk, expected);
    assert_eq!(
        task.steps[0].request.as_ref().unwrap().capability,
        capability
    );
    service.approve_if_automatic(task.id).unwrap();
    let awaiting = service.snapshot(0);
    assert_eq!(awaiting.phase, Phase::AwaitingApproval);
    assert!(awaiting.task.unwrap().steps[0].execution.is_none());
    service.approve(task.id).unwrap();
    let done = wait_for(service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(done.action_outcome, Some(ActionCompletion::Observed));
    let task = done.task.unwrap();
    let evidence = task.steps[0].execution.as_ref().unwrap();
    assert_eq!(
        evidence.evidence,
        Some(tools::EffectEvidence::LocalDocumentObservation)
    );
    evidence.message.clone()
}

#[test]
fn reviewed_documents_list_hash_verify_and_compare_across_two_scopes() {
    let (root, service, launcher) = fixture();
    service.set_trust_actions(true);
    assert_eq!(
        observation(
            &service,
            r#"list documents in Downloads folder "Intake""#,
            "files.list_documents"
        ),
        "\"report.txt\" · 3 bytes"
    );
    let digest = observation(
        &service,
        r#"checksum document "report.txt" in Downloads folder "Intake""#,
        "files.checksum_document",
    );
    assert!(digest.ends_with(CHECKSUM));
    let verified = observation(
        &service,
        &format!(
            r#"verify document "report.txt" in Downloads folder "Intake" against SHA-256 {}"#,
            CHECKSUM.to_uppercase()
        ),
        "files.verify_document",
    );
    assert!(verified.starts_with("SHA-256 matches"));
    let mismatch = observation(
        &service,
        &format!(
            r#"verify document "other.txt" in Documents folder "Review" against SHA-256 {CHECKSUM}"#
        ),
        "files.verify_document",
    );
    assert!(mismatch.starts_with("SHA-256 does not match"));
    assert!(observation(
        &service,
        r#"compare document "report.txt" in Downloads folder "Intake" with "copy.txt" in Documents folder "Review""#,
        "files.compare_documents",
    ).starts_with("Byte-for-byte match"));
    assert!(observation(
        &service,
        r#"compare document "report.txt" in Downloads folder "Intake" with "other.txt" in Documents folder "Review""#,
        "files.compare_documents",
    ).starts_with("Documents differ"));
    assert_eq!(
        fs::read(root.path().join("Downloads/Intake/report.txt")).unwrap(),
        b"abc"
    );
    assert_eq!(
        fs::read(root.path().join("Documents/Review/copy.txt")).unwrap(),
        b"abc"
    );
    assert_eq!(
        fs::read(root.path().join("Documents/Review/other.txt")).unwrap(),
        b"abd"
    );
    assert!(launcher.launched.lock().unwrap().is_empty());
    assert!(
        service
            .lock()
            .actions
            .iter()
            .all(|request| request.document_review.is_none())
    );
}

#[test]
fn stale_review_of_same_size_document_or_folder_cannot_return_a_result() {
    let (root, service, launcher) = fixture();
    let path = root.path().join("Downloads/Intake/report.txt");
    let task = service
        .plan_spoken(
            r#"checksum document "report.txt" in Downloads folder "Intake""#,
            Mode::Actions,
        )
        .unwrap();
    fs::rename(&path, path.with_extension("original")).unwrap();
    fs::write(&path, b"xyz").unwrap();
    service.approve(task.id).unwrap();
    let stale = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(stale.phase, Phase::Failed);
    assert!(
        stale
            .task
            .unwrap()
            .error
            .unwrap()
            .contains("reviewed document changed")
    );

    let review = service
        .plan_spoken(
            r#"list documents in Downloads folder "Intake""#,
            Mode::Actions,
        )
        .unwrap();
    let area = root.path().join("Downloads/Intake");
    fs::rename(&area, area.with_file_name("Saved")).unwrap();
    fs::create_dir(&area).unwrap();
    service.approve(review.id).unwrap();
    let result = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(result.phase, Phase::Failed);
    assert!(
        result
            .task
            .unwrap()
            .error
            .unwrap()
            .contains("reviewed folder changed")
    );
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn private_document_requests_never_reach_model_workflow_or_ambient() {
    struct NoModel;
    impl Planner for NoModel {
        fn plan(&self, _text: &str, _smart: bool) -> Result<tools::Reply, String> {
            panic!("a private document request reached the model")
        }
        fn name(&self) -> String {
            "fixture".into()
        }
    }

    let (_root, service, launcher) = fixture();
    service.set_planner(Some(Arc::new(NoModel)));
    for text in [
        r#"checksum document "Private.txt" in Documents folder "../hidden""#,
        r#"open Firefox then checksum document "Private.txt" in Downloads"#,
        r#"open Firefox then compare document "missing quote"#,
        r#"verify document "Private.txt" in Downloads against SHA-256 abc"#,
        r#"list documents in Projects"#,
        r#"list documents in Downloads folder ".hidden""#,
        r#"open Firefox then compare document folders Downloads with Documents"#,
        r#"compare document folders Downloads with Downloads"#,
    ] {
        assert!(!service.needs_model(text), "{text}");
        assert!(service.plan_smart(text).is_err(), "{text}");
    }
    let valid = "list documents in Documents";
    assert!(service.plan(valid, Mode::Work).is_err());
    assert!(service.preview_ambient_command(valid).unwrap().is_none());
    assert!(tools::parse_plan_json(r#"{"steps":[{"kind":"documents","command":{"operation":"list","folder":{"root":"documents","child":null}}}]}"#).is_err());
    let workflow = crate::workflows::Workflow {
        id: "fixture".into(),
        name: "Fixture".into(),
        triggers: vec![],
        steps: vec![crate::workflows::Step {
            id: "read".into(),
            action: crate::workflows::StepAction::RunAction {
                phrase: valid.into(),
            },
            requires: vec![],
            timeout_secs: None,
            on_failure: Default::default(),
        }],
    };
    assert!(workflow.validate(&std::env::temp_dir()).is_err());
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn inventory_comparison_reports_scope_and_sizes_without_claiming_byte_equality() {
    let (root, service, launcher) = fixture();
    let first = root.path().join("Downloads/Intake");
    let second = root.path().join("Documents/Review");
    fs::write(first.join("one.pdf"), b"fixture").unwrap();
    fs::write(first.join("shared.txt"), b"x").unwrap();
    fs::write(second.join("shared.txt"), b"y").unwrap();
    fs::write(first.join("changed.md"), b"short").unwrap();
    fs::write(second.join("changed.md"), b"longer").unwrap();
    let difference = observation(
        &service,
        r#"compare document folders Downloads folder "Intake" with Documents folder "Review""#,
        "files.compare_document_folders",
    );
    assert!(difference.starts_with("Compared names and byte sizes only. 1 "));
    assert!(difference.contains(r#"Only in "Downloads/Intake" · "one.pdf" · 7 bytes"#));
    assert!(difference.contains(r#"Only in "Documents/Review" · "copy.txt" · 3 bytes"#));
    assert!(difference.contains(
        r#"Different sizes · "changed.md" · 5 bytes in the first folder, 6 bytes in the second"#
    ));
    assert!(!difference.contains("Byte-for-byte match"));
    assert!(!difference.contains("fixture"));
    let bytes = observation(
        &service,
        r#"compare document "shared.txt" in Downloads folder "Intake" with "shared.txt" in Documents folder "Review""#,
        "files.compare_documents",
    );
    assert!(bytes.starts_with("Documents differ"));
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn folder_comparison_rechecks_both_folders_after_review() {
    let (root, service, _) = fixture();
    let task = service
        .plan_spoken(
            r#"compare document folders Downloads folder "Intake" with Documents folder "Review""#,
            Mode::Actions,
        )
        .unwrap();
    let scope = root.path().join("Documents/Review");
    fs::rename(&scope, scope.with_file_name("Saved")).unwrap();
    fs::create_dir(&scope).unwrap();
    service.approve(task.id).unwrap();
    let result = wait_for(&service, |snapshot| !snapshot.phase.is_busy());
    assert_eq!(result.phase, Phase::Failed);
    assert!(
        result
            .task
            .unwrap()
            .error
            .unwrap()
            .contains("reviewed folder changed")
    );
}

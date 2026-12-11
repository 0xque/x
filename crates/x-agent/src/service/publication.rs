//! Separate owner-reviewed publication of one already committed and tested artifact.
//! Planning is local/read-only; only approval can reach the GitHub publisher.

use std::path::PathBuf;
use std::time::Duration;

use uuid::Uuid;

use crate::github_publish::{Published, Spec};
use crate::grants::{Permission, Scope};
use crate::projects::Project;
use crate::verification::test_runner::TestEvidence;
use crate::worktrees::Manager;

use super::edit::{step, task};
use super::{AuditKind, Cancellation, Phase, Review, Service, Task, audit_best_effort, busy, emit};

const WORKTREE_FOLDER: &str = "X Worktrees";

pub(super) struct Pending {
    project: Project,
    run_id: Uuid,
    node_id: String,
    base_commit: String,
    remote: String,
    spec: Spec,
    test: TestEvidence,
}

impl Pending {
    pub(super) fn project_root(&self) -> PathBuf {
        self.project.root.clone()
    }
}

fn scope(pending: &Pending) -> Result<Scope, String> {
    let intent = serde_json::to_string(&serde_json::json!({
        "spec": pending.spec,
        "project": pending.project,
        "remote": pending.remote,
        "base_commit": pending.base_commit,
        "test": pending.test,
    }))
    .map_err(|_| "Could not bind the reviewed GitHub publication")?;
    Ok(Scope::Task {
        project_id: pending.project.id,
        run_id: pending.run_id,
        node_id: pending.node_id.clone(),
        intent,
    })
}

impl Service {
    #[allow(clippy::too_many_arguments)]
    pub fn plan_publish_pull_request(
        &self,
        project_id: &str,
        run_id: &str,
        node_id: &str,
        commit: &str,
        repository: &str,
        account: &str,
        base: &str,
        title: &str,
    ) -> Result<Task, String> {
        if self.lock().phase.is_busy() {
            return Err(busy(self.lock().phase));
        }
        let run_id = Uuid::parse_str(run_id)
            .ok()
            .filter(|run| !run.is_nil())
            .ok_or("Enter the exact nonempty X coding run UUID")?;
        let (review, project) =
            self.read_coding_worktree_review(&run_id.to_string(), node_id, true)?;
        if project.id.to_string() != project_id {
            return Err("The reviewed artifact belongs to a different registered project".into());
        }
        if !review.clean_inputs
            || review.current_commit != commit
            || review.recorded_artifact.as_deref() != Some(commit)
            || review.base_commit == commit
        {
            return Err(
                "Publication requires the exact clean recorded artifact commit currently under review"
                    .into(),
            );
        }
        let test = review
            .test_evidence
            .clone()
            .filter(|evidence| {
                review.test_matches_checkout == Some(true)
                    && evidence.passed == Some(true)
                    && evidence.commit == commit
            })
            .ok_or("Publication requires a passing recorded test result for this exact commit")?;

        let (directory, home) = self
            .workflow_dirs
            .lock()
            .map_err(|_| "Workflow storage is unavailable")?
            .clone()
            .ok_or("Workflow storage is not configured")?;
        let _support = directory
            .parent()
            .ok_or("Could not locate X's local data directory")?;
        let manager = Manager::new(home.join(WORKTREE_FOLDER), home);
        let remote = manager.github_remote_name(&project, repository)?;

        let nonce = Uuid::new_v4().simple().to_string();
        let short_commit = commit.get(..8).ok_or("Artifact commit is invalid")?;
        let branch = format!("x/{}-{}-{}", node_id, short_commit, nonce);
        let spec = Spec {
            repository: repository.into(),
            account: account.into(),
            base: base.into(),
            branch,
            commit: commit.into(),
            title: title.trim().into(),
        };
        crate::github_publish::validate_spec(&spec)?;
        let _registered = crate::tools::Action::PublishPullRequest {
            project: project.id.to_string(),
            run: run_id.to_string(),
            task: node_id.into(),
            repository: spec.repository.clone(),
            account: spec.account.clone(),
            base: spec.base.clone(),
            branch: spec.branch.clone(),
            commit: spec.commit.clone(),
            title: spec.title.clone(),
        }
        .validate()?;

        let description = format!(
            "Publish {} to {}:{} into {} as {}",
            &commit[..12],
            repository,
            spec.branch,
            spec.base,
            spec.account
        );
        let mut reviewed_step = step(
            &description,
            "network write: pushes one generated branch and creates one pull request; never merges",
        );
        reviewed_step.detail = format!(
            "GitHub account: {}. Repository: {}. Remote: {}. Title: {}. Commit: {}. Passing suite: {:?}.",
            spec.account, spec.repository, remote, spec.title, spec.commit, test.suite
        );
        let mut plan = task(
            {
                let mut state = self.lock();
                if state.phase.is_busy() {
                    return Err(busy(state.phase));
                }
                state.serial += 1;
                state.serial
            },
            &description,
            vec![reviewed_step],
            None,
        );
        plan.changed_files = Some(review.files.iter().map(|file| file.path.clone()).collect());
        plan.phase = Phase::AwaitingApproval;

        let mut state = self.lock();
        if state.phase.is_busy() {
            return Err(busy(state.phase));
        }
        state.phase = Phase::AwaitingApproval;
        state.review = Review::Required;
        state.actions.clear();
        state.guard = None;
        state.grants.clear();
        state.edit = None;
        state.workflow = None;
        state.graph_workflow = None;
        state.pending_tests = None;
        state.pending_integration = None;
        state.pending_publication = Some(Pending {
            project,
            run_id,
            node_id: node_id.into(),
            base_commit: review.base_commit,
            remote,
            spec,
            test,
        });
        state.project_command = None;
        state.create_workspace = false;
        state.task = Some(plan.clone());
        audit_best_effort(&mut state, AuditKind::Planned, None);
        emit(&mut state, "plan", &description);
        Ok(plan)
    }

    pub(super) fn run_pull_request_publication(&self, pending: Pending, stop: &Cancellation) {
        self.set_step(0, "running");
        let mut dispatched = false;
        let result = (|| -> Result<Published, String> {
            stop.check()?;
            let (review, project) = self.read_coding_worktree_review(
                &pending.run_id.to_string(),
                &pending.node_id,
                false,
            )?;
            if project != pending.project
                || review.base_commit != pending.base_commit
                || review.current_commit != pending.spec.commit
                || review.recorded_artifact.as_deref() != Some(pending.spec.commit.as_str())
                || !review.clean_inputs
                || review.test_matches_checkout != Some(true)
                || review.test_evidence.as_ref() != Some(&pending.test)
                || pending.test.passed != Some(true)
            {
                return Err("The reviewed artifact or its passing test evidence changed".into());
            }

            let (directory, home) = self
                .workflow_dirs
                .lock()
                .map_err(|_| "Workflow storage is unavailable")?
                .clone()
                .ok_or("Workflow storage is not configured")?;
            let _support = directory
                .parent()
                .ok_or("Could not locate X's local data directory")?;
            let manager = Manager::new(home.join(WORKTREE_FOLDER), home);
            if manager.github_remote_name(&project, &pending.spec.repository)? != pending.remote {
                return Err("The reviewed GitHub remote changed before publication".into());
            }
            crate::github_publish::validate_spec(&pending.spec)?;
            stop.check()?;

            let grants = self.scoped_grants();
            let exact_scope = scope(&pending)?;
            let receipt = grants.issue(
                Permission::PublishPullRequest,
                exact_scope.clone(),
                Duration::from_secs(60),
                1,
                true,
            )?;
            if stop.requested() {
                let _ = grants.revoke(&receipt);
                return Err("Stopped before GitHub publication".into());
            }
            grants.consume(&receipt, Permission::PublishPullRequest, &exact_scope)?;
            // The publisher checks Stop between bounded network operations.
            // An in-flight write cannot be undone, and must not be hidden.
            stop.check()?;
            dispatched = true;
            self.github_publisher
                .publish(&review.path, &pending.remote, &pending.spec, stop)
        })();

        match result {
            Ok(published) => {
                self.set_step(0, "done");
                self.finish_published(format!(
                    "Created pull request {} for exact commit {}. No merge performed.{}",
                    published.url,
                    published.commit,
                    if stop.requested() {
                        " Stop was requested after dispatch; the observed PR already exists."
                    } else {
                        ""
                    }
                ));
            }
            Err(_) if stop.requested() && !dispatched => {
                self.set_step(0, "cancelled");
                self.finish(
                    Phase::Cancelled,
                    None,
                    Some("Stopped before GitHub publication began".into()),
                    None,
                );
            }
            Err(error) => {
                self.set_step(0, "failed");
                let summary = dispatched.then(|| format!(
                    "Publication was dispatched and may be partial. Inspect https://github.com/{}/tree/{} for reviewed commit {} before deciding whether to retry. No automatic retry.",
                    pending.spec.repository, pending.spec.branch, pending.spec.commit
                ));
                self.finish(Phase::Failed, Some(error), summary, None);
            }
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_github_publisher(
        &mut self,
        publisher: std::sync::Arc<dyn crate::github_publish::Publisher>,
    ) {
        self.github_publisher = publisher;
    }
}

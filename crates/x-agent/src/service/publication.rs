//! Separate owner-reviewed publication of one already committed and tested artifact.
//! Planning is local/read-only; only approval can reach the GitHub publisher.

use std::path::PathBuf;
use std::time::Duration;

use uuid::Uuid;

use crate::github_publish::{Published, Spec};
use crate::grants::{Permission, Scope};
use crate::project_tasks::{ProjectTestConfig, Registry as ProjectTaskRegistry};
use crate::projects::Project;
use crate::verification::test_runner::TestEvidence;
use crate::worktrees::Manager;

use super::developer_journey::Journey;
use super::edit::{step, task};
use super::{
    AuditKind, Cancellation, Phase, Review, Service, State, Step, Task, audit_best_effort, busy,
    emit,
};

const WORKTREE_FOLDER: &str = "X Worktrees";

pub(super) struct Pending {
    project: Project,
    run_id: Uuid,
    node_id: String,
    base_commit: String,
    remote: String,
    spec: Spec,
    test: TestEvidence,
    developer_config: Option<ProjectTestConfig>,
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
        "developer_config": pending.developer_config,
    }))
    .map_err(|_| "Could not bind the reviewed GitHub publication")?;
    Ok(Scope::Task {
        project_id: pending.project.id,
        run_id: pending.run_id,
        node_id: pending.node_id.clone(),
        intent,
    })
}

struct PreparedReview {
    pending: Pending,
    description: String,
    reviewed_step: Step,
    changed_files: Vec<String>,
}

impl PreparedReview {
    fn install(self, state: &mut State) -> Task {
        state.serial += 1;
        let mut steps = vec![self.reviewed_step];
        if self.pending.developer_config.is_some() {
            steps.push(step(
                "Inspect CI for the published commit",
                "read-only GitHub check metadata for the verified pull request and exact commit",
            ));
        }
        let mut plan = task(state.serial, &self.description, steps, None);
        plan.changed_files = Some(self.changed_files);
        plan.phase = Phase::AwaitingApproval;
        if self.pending.developer_config.is_some() {
            plan.summary = Some("Coding artifact and independent fixed-suite tests verified. Review the exact changes and authorize publication separately; no GitHub write has occurred.".into());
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
        state.pending_publication = Some(self.pending);
        state.project_command = None;
        state.create_workspace = false;
        state.task = Some(plan.clone());
        audit_best_effort(state, AuditKind::Planned, None);
        emit(state, "plan", &self.description);
        plan
    }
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
        let phase = self.lock().phase;
        if phase.is_busy() {
            return Err(busy(phase));
        }
        let prepared = self.prepare_publication_review(
            project_id, run_id, node_id, commit, repository, account, base, title, true, None,
        )?;
        let mut state = self.lock();
        if state.phase.is_busy() {
            return Err(busy(state.phase));
        }
        Ok(prepared.install(&mut state))
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_publication_review(
        &self,
        project_id: &str,
        run_id: &str,
        node_id: &str,
        commit: &str,
        repository: &str,
        account: &str,
        base: &str,
        title: &str,
        reserve: bool,
        developer_config: Option<ProjectTestConfig>,
    ) -> Result<PreparedReview, String> {
        let run_id = Uuid::parse_str(run_id)
            .ok()
            .filter(|run| !run.is_nil())
            .ok_or("Enter the exact nonempty X coding run UUID")?;
        let (review, project) =
            self.read_coding_worktree_review(&run_id.to_string(), node_id, reserve)?;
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
            "GitHub account: {}. Repository: {}. Remote: {}. Title: {}. Commit: {}. Passing suite: {:?}. Review the exact diff with hex agent workflow review-worktree {} {}.",
            spec.account,
            spec.repository,
            remote,
            spec.title,
            spec.commit,
            test.suite,
            run_id,
            node_id
        );
        let changed_files = review.files.iter().map(|file| file.path.clone()).collect();
        Ok(PreparedReview {
            pending: Pending {
                project,
                run_id,
                node_id: node_id.into(),
                base_commit: review.base_commit,
                remote,
                spec,
                test,
                developer_config,
            },
            description,
            reviewed_step,
            changed_files,
        })
    }

    /// A successful native graph can prepare, never approve, the next task.
    /// The old worker still owns the project lease; reserve=false is only
    /// used by this exact graph handoff and execution after explicit approval.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_developer_publication(
        &self,
        journey: &Journey,
        task_id: u64,
        run: Uuid,
        commit: &str,
        evidence: &TestEvidence,
        stop: &Cancellation,
        summary: &str,
    ) -> Result<(), String> {
        stop.check()?;
        let prepared = self.prepare_publication_review(
            &journey.project.id.to_string(),
            &run.to_string(),
            "test",
            commit,
            &journey.target.repository,
            &journey.target.account,
            &journey.target.base,
            "Fix failing tests",
            false,
            Some(journey.config.clone()),
        )?;
        if prepared.pending.project != journey.project || prepared.pending.test != *evidence {
            return Err("The verified developer artifact changed before PR review".into());
        }
        let mut state = self.lock();
        if state.phase != Phase::Running
            || state.task.as_ref().is_none_or(|task| task.id != task_id)
        {
            return Err("The developer task is no longer active".into());
        }
        stop.check()?;
        // Finish and install the separately approved plan under the same
        // foreground lock. No idle gap permits a stale worker to replace
        // another task or lose a concurrent Stop request.
        super::lifecycle::finish_state(
            &mut state,
            Phase::Completed,
            None,
            Some(summary.into()),
            None,
            true,
        );
        if state.phase != Phase::Completed {
            return Ok(());
        }
        prepared.install(&mut state);
        Ok(())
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
            let support = directory
                .parent()
                .ok_or("Could not locate X's local data directory")?;
            if let Some(expected) = &pending.developer_config {
                let (configured_project, config) =
                    ProjectTaskRegistry::new(support.to_path_buf(), home.clone())
                        .test_suite(&project.id.to_string())?;
                if configured_project != project || config != *expected {
                    return Err(
                        "The owner developer configuration changed after publication review".into(),
                    );
                }
            }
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
                let ci = if pending.developer_config.is_some() {
                    self.read_published_ci(&published, stop)
                } else {
                    String::new()
                };
                self.finish_published(format!(
                    "Created pull request {} for exact commit {}. No merge performed.{}{}",
                    published.url,
                    published.commit,
                    ci,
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

    fn read_published_ci(&self, published: &Published, stop: &Cancellation) -> String {
        if stop.requested() {
            self.set_step(1, "cancelled");
            return " Hosted CI inspection was skipped after Stop.".into();
        }
        self.set_step(1, "running");
        match (self.github_ci_reader)(published, stop) {
            Ok(ci) => {
                self.set_step(1, "done");
                format!(
                    " Hosted CI: {} ({} checks reported).",
                    ci.state.label(),
                    ci.total
                )
            }
            Err(_) if stop.requested() => {
                self.set_step(1, "cancelled");
                " Hosted CI inspection was stopped.".into()
            }
            Err(error) => {
                self.set_step(1, "failed");
                format!(" Hosted CI could not be verified. {error}")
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

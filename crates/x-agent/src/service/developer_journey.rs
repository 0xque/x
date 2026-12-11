//! Local, deterministic developer requests. The owner supplies the registered
//! project, fixed test suite and PR target; neither a model nor a provider
//! can grant publication authority. A tested artifact only prepares a second review.

use crate::project_tasks::{ProjectTestConfig, PublicationTarget, Registry};
use crate::projects::Project;
use crate::workflows::dag::{
    ARTIFACT_VERSION, ArtifactInput, Graph, HarnessKind, InputProof, Job, Node,
};
use crate::workflows::model::OnFailure;

use super::{Cancellation, Service, Task};

pub(super) struct Journey {
    pub(super) project: Project,
    pub(super) config: ProjectTestConfig,
    pub(super) target: PublicationTarget,
}

impl Journey {
    pub(super) fn recheck(&self, registry: &Registry) -> Result<(), String> {
        let (project, config) = registry.test_suite(&self.project.id.to_string())?;
        if project != self.project || config != self.config {
            return Err(
                "Developer project or owner configuration changed; review a fresh request".into(),
            );
        }
        Ok(())
    }
}

/// Recognize the entire supported request before any model routing. Case
/// folding is ASCII-only so slicing the original registered name is safe.
pub(super) fn parse(input: &str) -> Option<Result<String, String>> {
    let spoken = crate::tools::strip_wake_word(input);
    let command = spoken.trim().trim_end_matches(['.', '?', '!']).trim_end();
    let lower = command.to_ascii_lowercase();
    let prefix = ["fix failing tests in ", "fix the failing tests in "]
        .into_iter()
        .find(|prefix| lower.starts_with(prefix))?;
    let suffix = [
        " and make a pr",
        " and create a pr",
        " and open a pr",
        " and make a pull request",
        " and create a pull request",
        " and open a pull request",
    ]
    .into_iter()
    .find(|suffix| lower.ends_with(suffix));
    // Do not send an unsupported developer/publication instruction to a
    // model that might reinterpret just part of it as a different action.
    let Some(suffix) = suffix else {
        return Some(Err(
            "Say fix failing tests in <registered project> and make a PR".into(),
        ));
    };
    if command.len() <= prefix.len() + suffix.len() {
        return Some(Err("Choose an exact registered project".into()));
    }
    let project = command[prefix.len()..command.len() - suffix.len()].trim();
    Some(
        if project.is_empty()
            || project.chars().count() > 80
            || project.chars().any(char::is_control)
        {
            Err("Choose an exact registered project name, alias or ID".into())
        } else {
            Ok(project.into())
        },
    )
}

fn graph(journey: &Journey) -> Result<Graph, String> {
    let project_id = journey.project.id.to_string();
    let fix = Node {
        id: "fix-tests".into(),
        after: vec![],
        requires: vec![],
        requires_verified: vec![],
        required_change: None,
        required_commit: true,
        inputs: vec![],
        job: Job::Harness {
            harness: HarnessKind::OpenCode,
            project_id: project_id.clone(),
            goal: format!(
                "Investigate and repair failing tests in this isolated project checkout. Use the owner-configured {} suite as the target. Prefer minimal implementation fixes; do not weaken or skip tests to make them pass. Produce a changed committed artifact. Do not publish, push, merge, change remotes, or modify the primary checkout.",
                journey.config.suite.label()
            ),
        },
        on_failure: OnFailure::Stop,
    };
    let test = Node {
        id: "test".into(),
        after: vec![],
        requires: vec![],
        requires_verified: vec![],
        required_change: None,
        required_commit: false,
        inputs: vec![ArtifactInput {
            node: fix.id.clone(),
            proof: InputProof::Committed,
        }],
        job: Job::Test {
            project_id,
            suite: journey.config.suite,
        },
        on_failure: OnFailure::Stop,
    };
    let graph = Graph {
        version: ARTIFACT_VERSION,
        id: format!("dev-{}", uuid::Uuid::new_v4().simple()),
        name: "Repair failing tests and prepare separate PR review".into(),
        triggers: vec![],
        roadmap: None,
        nodes: vec![fix, test],
    };
    graph.validate()?;
    Ok(graph)
}

impl Service {
    pub(super) fn plan_developer_journey(
        &self,
        query: &str,
        voice_route: Option<&Cancellation>,
    ) -> Result<Task, String> {
        let (directory, home) = self
            .workflow_dirs
            .lock()
            .map_err(|_| "Workflow storage is unavailable")?
            .clone()
            .ok_or("Workflow storage is not configured")?;
        let support = directory
            .parent()
            .ok_or("Local data directory unavailable")?;
        let registry = Registry::new(support.to_path_buf(), home.clone());
        let (project, config) = registry.test_suite(query)?;
        let target = config.publication.clone().ok_or(
            "Configure an exact GitHub repository, account and base together with this project's fixed test suite before requesting a PR"
        )?;
        crate::worktrees::Manager::new(home.join("X Worktrees"), home)
            .github_remote_name(&project, &target.repository)?;
        let journey = Journey {
            project,
            config,
            target,
        };
        let graph = graph(&journey)?;
        if let Some(route) = voice_route {
            route.check()?;
        }
        self.plan_graph_review_with_journey(graph, journey, voice_route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn developer_request_parses_whole_phrase_without_model_or_path_guessing() {
        assert_eq!(
            parse("Friday, fix the failing tests in Stale and make a PR.")
                .unwrap()
                .unwrap(),
            "Stale"
        );
        assert_eq!(
            parse("fix failing tests in İd and create a pull request")
                .unwrap()
                .unwrap(),
            "İd"
        );
        assert!(
            parse("fix failing tests in Stale and make a PR then delete files")
                .unwrap()
                .is_err()
        );
        assert!(parse("open Firefox").is_none());
    }
}

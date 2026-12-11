//! Reviewed execution for owner-configured project tasks.
//! Graph JSON may name only a registered task ID. argv, project root,
//! executable identity and readiness are resolved from local owner metadata.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use uuid::Uuid;

use super::dag::{Graph, Job, Node};
use super::scheduler::{Executor, Outcome};
use crate::cancellation::Cancellation;
use crate::grants::{Grants, Permission, Receipt, Scope};
use crate::project_processes::{ExecutableKey, Manager, Started};
use crate::project_tasks::{ProjectTask, Registry as TaskRegistry};
use crate::projects::{Project, Registry};
use crate::tools::Action;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Prepared {
    node: Node,
    project: Project,
    task: ProjectTask,
    executable: ExecutableKey,
}

impl Prepared {
    pub(crate) fn id(&self) -> &str {
        &self.node.id
    }

    pub(crate) fn project(&self) -> &Project {
        &self.project
    }

    pub(crate) fn description(&self) -> String {
        let argv = serde_json::to_string(&self.task.argv).unwrap_or_else(|_| "[]".into());
        let capability = Action::ProjectTaskStart {
            project: self.project.id.to_string(),
            task: self.task.id.clone(),
        }
        .capability();
        format!(
            "{} · [{}] project {} · configured task {} ({}) · argv {} · readiness {}",
            self.node.id,
            capability.id,
            self.project.name,
            self.task.name,
            self.task.id,
            argv,
            self.task.readiness.as_deref().unwrap_or("not configured")
        )
    }

    pub(crate) fn scope(&self, run: Uuid) -> Result<Scope, String> {
        if run.is_nil() {
            return Err("Invalid workflow run identity".into());
        }
        let capability = Action::ProjectTaskStart {
            project: self.project.id.to_string(),
            task: self.task.id.clone(),
        }
        .capability();
        let intent = serde_json::to_string(&serde_json::json!({
            "capability": capability.id,
            "node": self.node.id,
            "project": {
                "id": self.project.id,
                "root": self.project.root,
                "git_common_dir": self.project.git_common_dir,
            },
            "task": self.task,
            "executable": self.executable,
        }))
        .map_err(|_| "Could not encode project task review")?;
        Ok(Scope::Task {
            project_id: self.project.id,
            run_id: run,
            node_id: self.node.id.clone(),
            intent,
        })
    }
}

pub(crate) fn prepare(
    graph: &Graph,
    projects: &Registry,
    tasks: &TaskRegistry,
) -> Result<Vec<Prepared>, String> {
    graph.validate()?;
    graph
        .nodes
        .iter()
        .filter_map(|node| match &node.job {
            Job::ProjectTask {
                project_id,
                task_id,
            } => Some((node, project_id, task_id)),
            _ => None,
        })
        .map(|(node, project_id, task_id)| {
            let project = projects.validated_resolve(project_id)?;
            let (task_project, task) = tasks.validated_resolve(project_id, task_id)?;
            if task_project != project || task.project_id != project.id {
                return Err("Configured project task changed its registered project".into());
            }
            let executable = Manager::prepare(&project, &task)?;
            Ok(Prepared {
                node: node.clone(),
                project,
                task,
                executable,
            })
        })
        .collect()
}

struct Assignment {
    prepared: Prepared,
    receipt: Receipt,
    scope: Scope,
}

pub(crate) type Outputs = Arc<Mutex<HashMap<String, Started>>>;

pub(crate) struct ProjectTaskExecutor {
    run: Uuid,
    assignments: HashMap<String, Assignment>,
    support: PathBuf,
    home: PathBuf,
    manager: Arc<Manager>,
    grants: Arc<Grants>,
    outputs: Outputs,
    reasons: Mutex<HashMap<String, String>>,
}

impl ProjectTaskExecutor {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        run: Uuid,
        plans: Vec<(Prepared, Receipt)>,
        support: PathBuf,
        home: PathBuf,
        manager: Arc<Manager>,
        grants: Arc<Grants>,
    ) -> Result<Self, String> {
        if run.is_nil() {
            return Err("Invalid workflow run identity".into());
        }
        let mut assignments = HashMap::new();
        for (prepared, receipt) in plans {
            let scope = prepared.scope(run)?;
            grants.check(&receipt, Permission::QueueProjectTask, &scope)?;
            let id = prepared.id().to_owned();
            if assignments
                .insert(
                    id,
                    Assignment {
                        prepared,
                        receipt,
                        scope,
                    },
                )
                .is_some()
            {
                return Err("Duplicate configured project task assignment".into());
            }
        }
        Ok(Self {
            run,
            assignments,
            support,
            home,
            manager,
            grants,
            outputs: Arc::new(Mutex::new(HashMap::new())),
            reasons: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn with_outputs(mut self, outputs: Outputs) -> Self {
        self.outputs = outputs;
        self
    }

    fn note(&self, node: &str, reason: impl Into<String>) {
        if let Ok(mut reasons) = self.reasons.lock() {
            reasons.insert(node.to_owned(), reason.into());
        }
    }

    fn run(&self, assignment: &Assignment, stop: &Cancellation) -> Result<Started, String> {
        stop.check()?;
        let projects = Registry::new(self.support.clone(), self.home.clone());
        let tasks = TaskRegistry::new(self.support.clone(), self.home.clone());
        let project = projects.validated_resolve(&assignment.prepared.project.id.to_string())?;
        let (task_project, task) =
            tasks.validated_resolve(&project.id.to_string(), &assignment.prepared.task.id)?;
        if project != assignment.prepared.project
            || task_project != project
            || task != assignment.prepared.task
        {
            return Err("Configured project task changed after review".into());
        }
        assignment
            .prepared
            .executable
            .recheck(&assignment.prepared.task.argv[0])?;
        let resolved_scope = assignment.prepared.scope(self.run)?;
        self.grants.activate_job(
            &assignment.receipt,
            &assignment.scope,
            &resolved_scope,
            Permission::StartProjectTask,
        )?;
        self.grants.consume(
            &assignment.receipt,
            Permission::StartProjectTask,
            &resolved_scope,
        )?;
        let started = self
            .manager
            .start(&project, &task, &assignment.prepared.executable, stop)?;
        if started.readiness != task.readiness.as_deref().unwrap_or_default() {
            let _ = self.manager.stop(project.id, &task.id);
            return Err("Configured project task readiness changed during start".into());
        }
        Ok(started)
    }

    pub(crate) fn planned_projects(&self) -> Vec<Project> {
        self.assignments
            .values()
            .map(|assignment| assignment.prepared.project.clone())
            .collect()
    }
}

impl Executor for ProjectTaskExecutor {
    fn authorized(&self, node: &Node) -> bool {
        self.assignments.get(&node.id).is_some_and(|assignment| {
            assignment.prepared.node == *node
                && self
                    .grants
                    .check(
                        &assignment.receipt,
                        Permission::QueueProjectTask,
                        &assignment.scope,
                    )
                    .is_ok()
        })
    }

    fn outcome_reason(&self, node: &Node) -> Option<String> {
        self.reasons.lock().ok()?.get(&node.id).cloned()
    }

    fn execute(&self, node: Node, stop: Cancellation) -> Outcome {
        if !self.authorized(&node) {
            return Outcome::Failed;
        }
        if stop.requested() {
            return Outcome::Cancelled;
        }
        let assignment = &self.assignments[&node.id];
        match self.run(assignment, &stop) {
            Ok(started) => {
                if let Ok(mut outputs) = self.outputs.lock() {
                    outputs.insert(node.id.clone(), started);
                } else {
                    self.note(&node.id, "Project task output storage is unavailable");
                    return Outcome::Unverified;
                }
                self.note(
                    &node.id,
                    "Configured project task reached its reviewed loopback readiness endpoint",
                );
                Outcome::Verified
            }
            Err(reason) => {
                self.note(&node.id, reason);
                if stop.requested() {
                    Outcome::Cancelled
                } else {
                    Outcome::Failed
                }
            }
        }
    }
}

impl Drop for ProjectTaskExecutor {
    fn drop(&mut self) {
        for assignment in self.assignments.values() {
            let _ = self.grants.revoke(&assignment.receipt);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::net::TcpListener;
    use std::time::Duration;

    fn fixture() -> (
        tempfile::TempDir,
        Registry,
        TaskRegistry,
        Graph,
        Arc<Manager>,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let support = temp.path().join("support");
        let root = home.join("repo");
        fs::create_dir_all(&root).unwrap();
        let projects = Registry::new(support.clone(), home.clone());
        let project = projects.register("Demo", root.to_str().unwrap()).unwrap().0;
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let tasks = TaskRegistry::new(support.clone(), home.clone());
        tasks
            .set(
                &project.id.to_string(),
                "dev",
                "Development server",
                vec![
                    "python3".into(),
                    "-m".into(),
                    "http.server".into(),
                    port.to_string(),
                    "--bind".into(),
                    "127.0.0.1".into(),
                ],
                Some(&format!("http://127.0.0.1:{port}/")),
            )
            .unwrap();
        let graph = Graph {
            version: super::super::dag::PROOF_VERSION,
            id: "project-task".into(),
            name: "Project task".into(),
            triggers: vec![],
            roadmap: None,
            nodes: vec![Node {
                id: "dev".into(),
                after: vec![],
                requires: vec![],
                requires_verified: vec![],
                required_change: None,
                required_commit: false,
                inputs: vec![],
                job: Job::ProjectTask {
                    project_id: project.id.to_string(),
                    task_id: "dev".into(),
                },
                on_failure: super::super::model::OnFailure::Stop,
            }],
        };
        (temp, projects, tasks, graph, Arc::new(Manager::default()))
    }

    #[test]
    fn exact_registered_task_is_verified_only_after_readiness_and_remains_owned() {
        let (temp, projects, tasks, graph, manager) = fixture();
        let plans = prepare(&graph, &projects, &tasks).unwrap();
        let run = Uuid::new_v4();
        let grants = Arc::new(Grants::default());
        let scope = plans[0].scope(run).unwrap();
        let receipt = grants
            .issue(
                Permission::QueueProjectTask,
                scope,
                Duration::from_secs(120),
                1,
                true,
            )
            .unwrap();
        let support = temp.path().join("support");
        let home = temp.path().join("home");
        let executor = ProjectTaskExecutor::new(
            run,
            vec![(plans[0].clone(), receipt)],
            support,
            home,
            manager.clone(),
            grants,
        )
        .unwrap();
        assert_eq!(
            executor.execute(graph.nodes[0].clone(), Cancellation::default()),
            Outcome::Verified
        );
        let project = executor.planned_projects().pop().unwrap();
        assert!(manager.running(project.id, "dev").is_some());
        assert!(manager.stop(project.id, "dev").unwrap());
    }

    #[test]
    fn changed_task_metadata_cannot_use_reviewed_receipt() {
        let (temp, projects, tasks, graph, manager) = fixture();
        let plans = prepare(&graph, &projects, &tasks).unwrap();
        let run = Uuid::new_v4();
        let grants = Arc::new(Grants::default());
        let scope = plans[0].scope(run).unwrap();
        let receipt = grants
            .issue(
                Permission::QueueProjectTask,
                scope,
                Duration::from_secs(120),
                1,
                true,
            )
            .unwrap();
        let project = plans[0].project().clone();
        tasks
            .set(
                &project.id.to_string(),
                "dev",
                "Changed after review",
                vec![
                    "python3".into(),
                    "-m".into(),
                    "http.server".into(),
                    "9999".into(),
                ],
                Some("http://127.0.0.1:9999/"),
            )
            .unwrap();
        let executor = ProjectTaskExecutor::new(
            run,
            vec![(plans[0].clone(), receipt)],
            temp.path().join("support"),
            temp.path().join("home"),
            manager.clone(),
            grants,
        )
        .unwrap();
        assert_eq!(
            executor.execute(graph.nodes[0].clone(), Cancellation::default()),
            Outcome::Failed
        );
        assert!(manager.running(project.id, "dev").is_none());
    }
}

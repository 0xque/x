use x_agent::project_tasks::Registry as TaskRegistry;
use x_agent::projects::Registry;
use x_agent::service::Service;
use x_agent::session_links::Store as SessionStore;
use x_agent::workflows::paths;

use crate::control::{ControlReply, ProjectCommand};

pub(super) fn handle(service: &Service, command: ProjectCommand) -> ControlReply {
    run(service, command).unwrap_or_else(|error| ControlReply::error("refused", error))
}

fn run(service: &Service, command: ProjectCommand) -> Result<ControlReply, String> {
    let directory = crate::app_paths::support_dir().map_err(|error| error.to_string())?;
    let registry = Registry::new(directory.clone(), paths::home()?);
    match command {
        ProjectCommand::List => Ok(ControlReply::AgentProjects {
            projects: registry.list()?,
            registered: false,
        }),
        ProjectCommand::Register { name, path } => {
            let (project, registered) = registry.register(&name, &path)?;
            Ok(ControlReply::AgentProjects {
                projects: vec![project],
                registered,
            })
        }
        ProjectCommand::Use { query } => {
            let (project, changed) = service.select_registered_project(&query)?;
            let shown = project.root.display();
            if changed {
                Ok(ControlReply::done(format!(
                    "Selected {} ({shown})",
                    project.name
                )))
            } else {
                Ok(ControlReply::unchanged(format!(
                    "Already selected {} ({shown})",
                    project.name
                )))
            }
        }
        ProjectCommand::AliasAdd { id, alias } => {
            let (project, changed) = registry.add_alias(&id, &alias)?;
            if changed {
                Ok(ControlReply::done(format!(
                    "Added alias for {}",
                    project.name
                )))
            } else {
                Ok(ControlReply::unchanged("That alias already exists"))
            }
        }
        ProjectCommand::AliasRemove { id, alias } => {
            let (project, changed) = registry.remove_alias(&id, &alias)?;
            if changed {
                Ok(ControlReply::done(format!(
                    "Removed alias from {}",
                    project.name
                )))
            } else {
                Ok(ControlReply::unchanged("That alias was not registered"))
            }
        }
        ProjectCommand::TaskList { project } => {
            let (project, tasks) =
                TaskRegistry::new(directory.clone(), paths::home()?).list(&project)?;
            Ok(ControlReply::AgentProjectTasks {
                project: Box::new(project),
                tasks,
                changed: false,
            })
        }
        ProjectCommand::TaskSet {
            project,
            id,
            name,
            argv,
            readiness,
        } => {
            let tasks = TaskRegistry::new(directory.clone(), paths::home()?);
            let (task, changed) = tasks.set(&project, &id, &name, argv, readiness.as_deref())?;
            let project = registry.validated_resolve(&task.project_id.to_string())?;
            Ok(ControlReply::AgentProjectTasks {
                project: Box::new(project),
                tasks: vec![task],
                changed,
            })
        }
        ProjectCommand::TaskRemove { project, id } => {
            let tasks = TaskRegistry::new(directory.clone(), paths::home()?);
            let project = registry.validated_resolve(&project)?;
            let changed = tasks.remove(&project.id.to_string(), &id)?;
            Ok(ControlReply::AgentProjectTasks {
                project: Box::new(project),
                tasks: vec![],
                changed,
            })
        }
        ProjectCommand::Forget { id } => {
            let project = registry
                .list()?
                .into_iter()
                .find(|project| project.id.to_string() == id);
            if registry.forget(&id)? {
                if let Some(project) = project {
                    TaskRegistry::new(directory.clone(), paths::home()?)
                        .forget_project(project.id)
                        .map_err(|error| {
                            format!("Project removed, but task metadata remains: {error}")
                        })?;
                    SessionStore::new(directory)
                        .forget_project(project.id)
                        .map_err(|error| {
                            format!("Project removed, but session metadata remains: {error}")
                        })?;
                }
                Ok(ControlReply::done("Project removed from X's registry"))
            } else {
                Ok(ControlReply::unchanged("No project has that ID"))
            }
        }
    }
}

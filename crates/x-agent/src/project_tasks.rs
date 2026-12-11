//! Owner-configured, argv-only project tasks.
//!
//! Project tasks are local metadata, never model-authored commands. A task is
//! tied to one registered project identity, runs in that project's exact root,
//! and may optionally declare one loopback HTTP readiness URL.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::{Host, Url};
use uuid::Uuid;

use crate::projects::{Project, Registry as ProjectRegistry};
use crate::verification::test_runner::Suite;

const FILE: &str = "x-project-tasks.json";
const LOCK: &str = "x-project-tasks.lock";
const VERSION: u32 = 1;
const MAX_TASKS: usize = 512;
const MAX_TASKS_PER_PROJECT: usize = 32;
const MAX_ARGS: usize = 24;
const MAX_ARG_CHARS: usize = 180;
const MAX_BYTES: usize = 1024 * 1024;

const PROGRAMS: &[&str] = &[
    "npm", "pnpm", "yarn", "bun", "cargo", "node", "deno", "python", "python3", "uv",
];

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTask {
    pub project_id: Uuid,
    pub id: String,
    pub name: String,
    pub argv: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<String>,
}

impl ProjectTask {
    pub fn command_summary(&self) -> String {
        format!("{} {}", self.argv[0], self.argv[1..].join(" "))
            .trim()
            .to_string()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTestConfig {
    pub project_id: Uuid,
    pub suite: Suite,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<PublicationTarget>,
}

/// Local owner settings, not a permission grant or model-authored destination.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationTarget {
    pub repository: String,
    pub account: String,
    pub base: String,
}

impl PublicationTarget {
    pub fn validate(&self) -> Result<(), String> {
        crate::github_publish::validate_target(&self.repository, &self.account, &self.base)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Data {
    version: u32,
    tasks: Vec<ProjectTask>,
    #[serde(default)]
    tests: Vec<ProjectTestConfig>,
}

pub struct Registry {
    directory: PathBuf,
    home: PathBuf,
}

impl Registry {
    pub fn new(directory: PathBuf, home: PathBuf) -> Self {
        Self { directory, home }
    }

    pub fn list(&self, project: &str) -> Result<(Project, Vec<ProjectTask>), String> {
        let project = self.projects().validated_resolve(project)?;
        let mut tasks = self
            .read()?
            .tasks
            .into_iter()
            .filter(|task| task.project_id == project.id)
            .collect::<Vec<_>>();
        tasks.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((project, tasks))
    }

    pub fn set(
        &self,
        project: &str,
        id: &str,
        name: &str,
        argv: Vec<String>,
        readiness: Option<&str>,
    ) -> Result<(ProjectTask, bool), String> {
        let project = self.projects().validated_resolve(project)?;
        let task = ProjectTask {
            project_id: project.id,
            id: normalize_id(id)?,
            name: normalize_name(name)?,
            argv: validate_argv(argv)?,
            readiness: readiness.map(normalize_readiness).transpose()?,
        };
        self.update(|data| {
            let per_project = data
                .tasks
                .iter()
                .filter(|existing| existing.project_id == project.id)
                .count();
            if let Some(existing) = data
                .tasks
                .iter_mut()
                .find(|existing| existing.project_id == project.id && existing.id == task.id)
            {
                if *existing == task {
                    return Ok((task.clone(), false));
                }
                *existing = task.clone();
                return Ok((task, true));
            }
            if data.tasks.len() >= MAX_TASKS || per_project >= MAX_TASKS_PER_PROJECT {
                return Err("The project task registry is full".into());
            }
            data.tasks.push(task.clone());
            Ok((task, true))
        })
    }

    pub fn remove(&self, project: &str, id: &str) -> Result<bool, String> {
        let project = self.projects().validated_resolve(project)?;
        let id = normalize_id(id)?;
        self.update(|data| {
            let old = data.tasks.len();
            data.tasks
                .retain(|task| !(task.project_id == project.id && task.id == id));
            let changed = data.tasks.len() != old;
            Ok((changed, changed))
        })
        .map(|(removed, _)| removed)
    }

    pub fn test_suite(&self, project: &str) -> Result<(Project, ProjectTestConfig), String> {
        let project = self.projects().validated_resolve(project)?;
        let matches = self
            .read()?
            .tests
            .into_iter()
            .filter(|entry| entry.project_id == project.id)
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [config] => Ok((project, config.clone())),
            [] => Err("No fixed test suite is configured for that project".into()),
            _ => Err("Project test-suite configuration is ambiguous".into()),
        }
    }

    pub fn set_test_suite(
        &self,
        project: &str,
        suite: Suite,
    ) -> Result<(ProjectTestConfig, bool), String> {
        self.set_developer_config(project, suite, None)
    }

    pub fn set_developer_config(
        &self,
        project: &str,
        suite: Suite,
        publication: Option<PublicationTarget>,
    ) -> Result<(ProjectTestConfig, bool), String> {
        let project = self.projects().validated_resolve(project)?;
        if let Some(target) = &publication {
            target.validate()?;
            crate::worktrees::Manager::new(self.home.join("X Worktrees"), self.home.clone())
                .github_remote_name(&project, &target.repository)?;
        }
        let config = ProjectTestConfig {
            project_id: project.id,
            suite,
            publication,
        };
        self.update(|data| {
            if let Some(existing) = data
                .tests
                .iter_mut()
                .find(|entry| entry.project_id == project.id)
            {
                if *existing == config {
                    return Ok((config.clone(), false));
                }
                *existing = config.clone();
                return Ok((config, true));
            }
            if data.tests.len() >= MAX_TASKS {
                return Err("The project test-suite registry is full".into());
            }
            data.tests.push(config.clone());
            Ok((config, true))
        })
    }

    pub fn clear_test_suite(&self, project: &str) -> Result<(Project, bool), String> {
        let project = self.projects().validated_resolve(project)?;
        let changed = self
            .update(|data| {
                let old = data.tests.len();
                data.tests.retain(|entry| entry.project_id != project.id);
                let changed = data.tests.len() != old;
                Ok((changed, changed))
            })?
            .0;
        Ok((project, changed))
    }

    pub fn forget_project(&self, project_id: Uuid) -> Result<usize, String> {
        if project_id.is_nil() {
            return Err("Project ID is invalid".into());
        }
        self.update(|data| {
            let old_tasks = data.tasks.len();
            let old_tests = data.tests.len();
            data.tasks.retain(|task| task.project_id != project_id);
            data.tests.retain(|entry| entry.project_id != project_id);
            let removed = old_tasks - data.tasks.len() + old_tests - data.tests.len();
            Ok((removed, removed > 0))
        })
        .map(|(removed, _)| removed)
    }

    /// Resolve only a task from a project that still points to its exact saved root.
    pub fn validated_resolve(
        &self,
        project: &str,
        task: &str,
    ) -> Result<(Project, ProjectTask), String> {
        let project = self.projects().validated_resolve(project)?;
        let wanted = task.trim().to_ascii_lowercase();
        if wanted.is_empty() {
            return Err("Enter an exact project task ID or name".into());
        }
        let matches = self
            .read()?
            .tasks
            .into_iter()
            .filter(|entry| {
                entry.project_id == project.id
                    && (entry.id.eq_ignore_ascii_case(&wanted)
                        || entry.name.trim().eq_ignore_ascii_case(task.trim()))
            })
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [] => Err("No configured task matches that exact project task ID or name".into()),
            [task] => Ok((project, task.clone())),
            _ => Err("Several configured tasks have that name; use the exact task ID".into()),
        }
    }

    fn projects(&self) -> ProjectRegistry {
        ProjectRegistry::new(self.directory.clone(), self.home.clone())
    }

    fn read(&self) -> Result<Data, String> {
        let path = self.directory.join(FILE);
        let file = match open_regular(&path, false) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Data {
                    version: VERSION,
                    tasks: vec![],
                    tests: vec![],
                });
            }
            Err(error) => return Err(format!("Could not read project tasks: {error}")),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("Could not read project tasks: {error}"))?;
        if bytes.len() > MAX_BYTES {
            return Err("The project task registry is too large".into());
        }
        let data: Data =
            serde_json::from_slice(&bytes).map_err(|_| "Could not decode project tasks")?;
        if data.version != VERSION || data.tasks.len() > MAX_TASKS || data.tests.len() > MAX_TASKS {
            return Err("The project task registry uses an unsupported schema".into());
        }
        let mut keys = HashSet::new();
        let mut counts = std::collections::HashMap::<Uuid, usize>::new();
        for task in &data.tasks {
            validate_task(task)?;
            if !keys.insert((task.project_id, task.id.clone())) {
                return Err("The project task registry has duplicate task IDs".into());
            }
            let count = counts.entry(task.project_id).or_default();
            *count += 1;
            if *count > MAX_TASKS_PER_PROJECT {
                return Err("A project has too many configured tasks".into());
            }
        }
        let mut test_projects = HashSet::new();
        for config in &data.tests {
            if let Some(target) = &config.publication {
                target.validate()?;
            }
            if config.project_id.is_nil() || !test_projects.insert(config.project_id) {
                return Err(
                    "The project test-suite registry has an invalid or duplicate entry".into(),
                );
            }
        }
        Ok(data)
    }

    fn update<T>(
        &self,
        change: impl FnOnce(&mut Data) -> Result<(T, bool), String>,
    ) -> Result<(T, bool), String> {
        fs::create_dir_all(&self.directory)
            .map_err(|error| format!("Could not create project task storage: {error}"))?;
        let lock = open_regular(&self.directory.join(LOCK), true)
            .map_err(|error| format!("Could not open project task lock: {error}"))?;
        lock.try_lock()
            .map_err(|error| format!("Could not lock project tasks: {error}"))?;
        let result: Result<(T, bool), String> = (|| {
            let mut data = self.read()?;
            let (value, changed) = change(&mut data)?;
            if changed {
                self.write(&data)?;
            }
            Ok((value, changed))
        })();
        let unlocked = lock.unlock();
        let value = result?;
        unlocked.map_err(|error| format!("Could not unlock project tasks: {error}"))?;
        Ok(value)
    }

    fn write(&self, data: &Data) -> Result<(), String> {
        let bytes = serde_json::to_vec(data).map_err(|_| "Could not encode project tasks")?;
        if bytes.len() > MAX_BYTES {
            return Err("The project task registry is too large".into());
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)
            .map_err(|error| format!("Could not create project task update: {error}"))?;
        #[cfg(unix)]
        file.as_file_mut()
            .set_permissions(private_permissions())
            .map_err(|error| format!("Could not secure project task update: {error}"))?;
        file.write_all(&bytes)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|error| format!("Could not save project tasks: {error}"))?;
        file.persist(self.directory.join(FILE))
            .map_err(|error| format!("Could not save project tasks: {}", error.error))?;
        #[cfg(unix)]
        File::open(&self.directory)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| format!("Could not sync project task storage: {error}"))?;
        Ok(())
    }
}

pub(crate) fn validate_task(task: &ProjectTask) -> Result<(), String> {
    if task.project_id.is_nil()
        || normalize_id(&task.id)? != task.id
        || normalize_name(&task.name)? != task.name
        || validate_argv(task.argv.clone())? != task.argv
        || task
            .readiness
            .as_deref()
            .map(normalize_readiness)
            .transpose()?
            != task.readiness
    {
        return Err("The project task registry has an invalid entry".into());
    }
    Ok(())
}

pub fn normalize_id(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty()
        || id.len() > 40
        || !id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
        || !id
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
    {
        return Err("Task ID must be 1-40 lowercase letters, digits, '-' or '_'".into());
    }
    Ok(id)
}

fn normalize_name(raw: &str) -> Result<String, String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("Task name must be 1-80 printable characters".into());
    }
    Ok(name)
}

fn validate_argv(argv: Vec<String>) -> Result<Vec<String>, String> {
    if argv.is_empty() || argv.len() > MAX_ARGS {
        return Err(format!("Project tasks require 1-{MAX_ARGS} argv items"));
    }
    let program = argv[0].trim().to_ascii_lowercase();
    if !PROGRAMS.contains(&program.as_str()) || argv[0] != program {
        return Err(format!(
            "Project task program must be one of: {}",
            PROGRAMS.join(", ")
        ));
    }
    if argv.iter().any(|arg| {
        arg.is_empty() || arg.chars().count() > MAX_ARG_CHARS || arg.chars().any(char::is_control)
    }) {
        return Err(format!(
            "Each project task argument must be 1-{MAX_ARG_CHARS} printable characters"
        ));
    }
    Ok(argv)
}

fn normalize_readiness(raw: &str) -> Result<String, String> {
    let mut url = Url::parse(raw.trim()).map_err(|_| "Readiness must be a valid URL")?;
    if url.scheme() != "http"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_none()
        || url.fragment().is_some()
    {
        return Err(
            "Readiness must be an HTTP loopback URL with an explicit port and no credentials"
                .into(),
        );
    }
    let loopback = match url.host() {
        Some(Host::Domain(host)) if host.eq_ignore_ascii_case("localhost") => {
            url.set_host(Some("127.0.0.1"))
                .map_err(|_| "Could not normalize localhost readiness")?;
            true
        }
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        _ => false,
    };
    if !loopback || url.as_str().len() > 300 {
        return Err("Readiness may target loopback HTTP only".into());
    }
    Ok(url.to_string())
}

fn open_regular(path: &Path, create: bool) -> std::io::Result<File> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(std::io::Error::other("Expected a regular file"));
        }
        Ok(_) => {}
        Err(error) if create && error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut options = OpenOptions::new();
    options.read(true).write(create).create(create);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

#[cfg(unix)]
fn private_permissions() -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    fs::Permissions::from_mode(0o600)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Registry, Project) {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let support = temp.path().join("support");
        let root = home.join("src/demo");
        fs::create_dir_all(&root).unwrap();
        let projects = ProjectRegistry::new(support.clone(), home.clone());
        let project = projects.register("Demo", "~/src/demo").unwrap().0;
        (temp, Registry::new(support, home), project)
    }

    #[test]
    fn owner_configured_argv_round_trips_and_is_project_scoped() {
        let (_temp, registry, project) = fixture();
        let (task, changed) = registry
            .set(
                &project.id.to_string(),
                "dev",
                "Development server",
                vec!["npm".into(), "run".into(), "dev".into()],
                Some("http://localhost:3000/health"),
            )
            .unwrap();
        assert!(changed);
        assert_eq!(
            task.readiness.as_deref(),
            Some("http://127.0.0.1:3000/health")
        );
        assert_eq!(
            registry.list(&project.id.to_string()).unwrap().1,
            std::slice::from_ref(&task)
        );
        assert_eq!(
            registry
                .validated_resolve(&project.name, "Development server")
                .unwrap()
                .1,
            task
        );
    }

    #[test]
    fn shells_paths_and_non_loopback_readiness_are_refused() {
        let (_temp, registry, project) = fixture();
        for argv in [
            vec!["sh".into(), "-c".into(), "npm run dev".into()],
            vec!["bash".into(), "-lc".into(), "npm run dev".into()],
            vec!["/usr/bin/npm".into(), "run".into(), "dev".into()],
            vec!["sudo".into(), "npm".into(), "run".into(), "dev".into()],
        ] {
            assert!(
                registry
                    .set(&project.name, "dev", "Dev", argv, None)
                    .is_err()
            );
        }
        for url in [
            "https://localhost:3000/",
            "http://example.com:3000/",
            "http://127.0.0.1/",
            "http://user@127.0.0.1:3000/",
            "http://127.0.0.1:3000/#fragment",
        ] {
            assert!(
                registry
                    .set(
                        &project.name,
                        "dev",
                        "Dev",
                        vec!["npm".into(), "run".into(), "dev".into()],
                        Some(url),
                    )
                    .is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn remove_and_forget_project_change_only_task_metadata() {
        let (_temp, registry, project) = fixture();
        registry
            .set(
                &project.name,
                "check",
                "Check",
                vec!["cargo".into(), "check".into()],
                None,
            )
            .unwrap();
        assert!(registry.remove(&project.name, "check").unwrap());
        assert!(!registry.remove(&project.name, "check").unwrap());
        registry
            .set(
                &project.name,
                "check",
                "Check",
                vec!["cargo".into(), "check".into()],
                None,
            )
            .unwrap();
        assert_eq!(registry.forget_project(project.id).unwrap(), 1);
        assert!(registry.list(&project.name).unwrap().1.is_empty());
    }
    #[test]
    fn fixed_test_suite_is_one_owner_config_per_registered_project() {
        let (_temp, registry, project) = fixture();
        assert!(registry.test_suite(&project.name).is_err());
        let (configured, changed) = registry
            .set_test_suite(&project.name, Suite::CargoWorkspace)
            .unwrap();
        assert!(changed);
        assert_eq!(configured.project_id, project.id);
        assert_eq!(configured.suite, Suite::CargoWorkspace);
        assert_eq!(
            registry.test_suite(&project.id.to_string()).unwrap().1,
            configured
        );
        assert!(
            !registry
                .set_test_suite(&project.name, Suite::CargoWorkspace)
                .unwrap()
                .1
        );
        assert!(
            registry
                .set_test_suite(&project.name, Suite::CargoAgent)
                .unwrap()
                .1
        );
        assert_eq!(
            registry.test_suite(&project.name).unwrap().1.suite,
            Suite::CargoAgent
        );
        let (_, cleared) = registry.clear_test_suite(&project.name).unwrap();
        assert!(cleared);
        assert!(registry.test_suite(&project.name).is_err());
    }

    #[test]
    fn forgetting_project_removes_tasks_and_fixed_test_suite_together() {
        let (_temp, registry, project) = fixture();
        registry
            .set(
                &project.name,
                "dev",
                "Dev",
                vec!["npm".into(), "run".into(), "dev".into()],
                None,
            )
            .unwrap();
        registry.set_test_suite(&project.name, Suite::Npm).unwrap();
        assert_eq!(registry.forget_project(project.id).unwrap(), 2);
        assert!(registry.list(&project.name).unwrap().1.is_empty());
        assert!(registry.test_suite(&project.name).is_err());
    }
}

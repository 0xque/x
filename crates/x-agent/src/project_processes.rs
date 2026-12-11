//! Owned long-running project processes with verified loopback readiness.
//! No shell is involved. A process is retained only after readiness succeeds,
//! and the manager kills every owned process group when it is dropped.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
#[cfg(unix)]
use uuid::Uuid;

#[cfg(not(target_os = "linux"))]
use crate::cancellation::Cancellation;
#[cfg(not(target_os = "linux"))]
use crate::project_tasks::ProjectTask;
#[cfg(not(target_os = "linux"))]
use crate::projects::Project;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Manager;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use linux::{test_readiness_port, test_server_argv};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExecutableKey {
    path: PathBuf,
    len: u64,
    modified_ns: u128,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl ExecutableKey {
    pub fn resolve(program: &str) -> Result<Self, String> {
        let found = crate::tools::which(program)
            .ok_or_else(|| format!("Configured project task program {program:?} is unavailable"))?;
        Self::from_path(Path::new(&found))
    }

    fn from_path(path: &Path) -> Result<Self, String> {
        let canonical = path
            .canonicalize()
            .map_err(|_| "Configured task executable is unavailable")?;
        let metadata =
            fs::metadata(&canonical).map_err(|_| "Configured task executable is unavailable")?;
        if !metadata.is_file() {
            return Err("Configured task executable is not a regular file".into());
        }
        let modified_ns = metadata
            .modified()
            .map_err(|_| "Task executable modification time is unavailable")?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Task executable modification time is invalid")?
            .as_nanos();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if metadata.permissions().mode() & 0o111 == 0 {
                return Err("Configured task executable is not executable".into());
            }
            Ok(Self {
                path: canonical,
                len: metadata.len(),
                modified_ns,
                dev: metadata.dev(),
                ino: metadata.ino(),
            })
        }
        #[cfg(windows)]
        {
            Ok(Self {
                path: canonical,
                len: metadata.len(),
                modified_ns,
            })
        }
    }

    pub fn recheck(&self, program: &str) -> Result<(), String> {
        let current = Self::resolve(program)?;
        if current != *self {
            return Err("The configured task executable changed after review".into());
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Started {
    pub project_id: Uuid,
    pub task_id: String,
    pub readiness: String,
    pub pid: u32,
    /// Unique ownership generation; a reused PID can never satisfy old proof.
    pub instance: Uuid,
}

// Do not fall back to an HTTP-only readiness claim or detached process
// on platforms that cannot prove which owned process accepted the connection.
#[cfg(not(target_os = "linux"))]
#[derive(Default)]
pub struct Manager {}

#[cfg(not(target_os = "linux"))]
impl Manager {
    pub fn prepare(_: &Project, _: &ProjectTask) -> Result<ExecutableKey, String> {
        Err("Verified project-task process ownership is unavailable on this platform".into())
    }

    pub fn start(
        &self,
        _: &Project,
        _: &ProjectTask,
        _: &ExecutableKey,
        _: &Cancellation,
    ) -> Result<Started, String> {
        Err("Verified project-task process ownership is unavailable on this platform".into())
    }

    pub fn stop(&self, _: Uuid, _: &str) -> Result<bool, String> {
        Ok(false)
    }

    pub fn running(&self, _: Uuid, _: &str) -> Option<Started> {
        None
    }

    pub fn is_running(&self, _: &Started) -> bool {
        false
    }

    pub(crate) fn with_live_endpoint<T>(
        &self,
        _: &Started,
        _: &Cancellation,
        _: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        Err("Verified project-task process ownership is unavailable on this platform".into())
    }
}

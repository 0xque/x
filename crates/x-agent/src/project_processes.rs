//! Owned long-running project processes with verified loopback readiness.
//! No shell is involved. A process is retained only after readiness succeeds,
//! and the manager kills every owned process group when it is dropped.

use std::collections::HashMap;
use std::fs;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(all(test, unix))]
use std::net::TcpListener;
#[cfg(unix)]
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Child;
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
#[cfg(unix)]
use std::time::{Duration, Instant};

use serde::Serialize;
#[cfg(unix)]
use url::{Host, Url};
use uuid::Uuid;

use crate::cancellation::Cancellation;
use crate::project_tasks::ProjectTask;
use crate::projects::Project;

#[cfg(unix)]
const READY_TIMEOUT: Duration = Duration::from_secs(20);
#[cfg(unix)]
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
#[cfg(unix)]
const POLL: Duration = Duration::from_millis(100);
#[cfg(unix)]
const MAX_HTTP_HEAD: usize = 1024;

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

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    project: Uuid,
    task: String,
}

struct Running {
    child: Child,
    readiness: String,
    pid: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Started {
    pub project_id: Uuid,
    pub task_id: String,
    pub readiness: String,
    pub pid: u32,
}

#[derive(Default)]
pub struct Manager {
    running: Mutex<HashMap<Key, Running>>,
}

impl Manager {
    pub fn prepare(project: &Project, task: &ProjectTask) -> Result<ExecutableKey, String> {
        if project.id != task.project_id {
            return Err("Configured task is not owned by the reviewed project".into());
        }
        if task.readiness.is_none() {
            return Err(
                "Long-running project tasks require a configured loopback readiness URL".into(),
            );
        }
        ExecutableKey::resolve(&task.argv[0])
    }

    pub fn start(
        &self,
        project: &Project,
        task: &ProjectTask,
        executable: &ExecutableKey,
        stop: &Cancellation,
    ) -> Result<Started, String> {
        stop.check()?;
        if project.id != task.project_id {
            return Err("Configured task changed projects after review".into());
        }
        executable.recheck(&task.argv[0])?;
        let readiness = task
            .readiness
            .as_deref()
            .ok_or("Long-running project task has no readiness URL")?;

        #[cfg(not(unix))]
        {
            let _ = (project, task, executable, readiness);
            Err("Owned long-running project processes are not implemented on this platform".into())
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;

            let endpoint = ReadyEndpoint::parse(readiness)?;
            let root = project
                .root
                .canonicalize()
                .map_err(|_| "Registered project root is unavailable")?;
            if root != project.root {
                return Err("Registered project root changed after review".into());
            }
            let key = Key {
                project: project.id,
                task: task.id.clone(),
            };
            {
                let mut running = self
                    .running
                    .lock()
                    .map_err(|_| "Project process storage is unavailable")?;
                reap_finished(&mut running);
                if running.contains_key(&key) {
                    return Err("That project task is already running".into());
                }
            }

            let mut command = Command::new(executable.path());
            command
                .args(&task.argv[1..])
                .current_dir(&root)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0);
            let mut child = command
                .spawn()
                .map_err(|error| format!("Could not start configured project task: {error}"))?;
            let pid = child.id();
            let deadline = Instant::now() + READY_TIMEOUT;
            loop {
                if stop.requested() {
                    terminate_owned(&mut child);
                    return Err("Stopped".into());
                }
                match child.try_wait() {
                    Ok(Some(_)) => {
                        let _ = child.wait();
                        return Err(
                            "Configured project task exited before loopback readiness".into()
                        );
                    }
                    Ok(None) => {}
                    Err(error) => {
                        terminate_owned(&mut child);
                        return Err(format!(
                            "Could not inspect configured project task: {error}"
                        ));
                    }
                }
                if endpoint.ready()? {
                    break;
                }
                if Instant::now() >= deadline {
                    terminate_owned(&mut child);
                    return Err("Configured project task did not become ready in 20 seconds".into());
                }
                std::thread::sleep(POLL);
            }
            stop.check().inspect_err(|_| terminate_owned(&mut child))?;

            let started = Started {
                project_id: project.id,
                task_id: task.id.clone(),
                readiness: readiness.to_owned(),
                pid,
            };
            let mut running = self
                .running
                .lock()
                .map_err(|_| "Project process storage is unavailable")?;
            reap_finished(&mut running);
            if running.contains_key(&key) {
                terminate_owned(&mut child);
                return Err(
                    "That project task started concurrently; the duplicate was stopped".into(),
                );
            }
            running.insert(
                key,
                Running {
                    child,
                    readiness: readiness.to_owned(),
                    pid,
                },
            );
            Ok(started)
        }
    }

    pub fn stop(&self, project: Uuid, task: &str) -> Result<bool, String> {
        let key = Key {
            project,
            task: task.to_owned(),
        };
        let mut running = self
            .running
            .lock()
            .map_err(|_| "Project process storage is unavailable")?;
        reap_finished(&mut running);
        let Some(mut process) = running.remove(&key) else {
            return Ok(false);
        };
        terminate_owned(&mut process.child);
        Ok(true)
    }

    pub fn is_running(&self, expected: &Started) -> bool {
        self.running(expected.project_id, &expected.task_id)
            .as_ref()
            == Some(expected)
    }

    pub fn running(&self, project: Uuid, task: &str) -> Option<Started> {
        let mut running = self.running.lock().ok()?;
        reap_finished(&mut running);
        let key = Key {
            project,
            task: task.to_owned(),
        };
        running.get(&key).map(|entry| Started {
            project_id: project,
            task_id: task.to_owned(),
            readiness: entry.readiness.clone(),
            pid: entry.pid,
        })
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        let Ok(mut running) = self.running.lock() else {
            return;
        };
        for (_, mut process) in running.drain() {
            terminate_owned(&mut process.child);
        }
    }
}

fn reap_finished(running: &mut HashMap<Key, Running>) {
    running.retain(|_, process| match process.child.try_wait() {
        Ok(Some(_)) => {
            let _ = process.child.wait();
            false
        }
        Ok(None) => true,
        Err(_) => false,
    });
}

#[cfg(unix)]
fn terminate_owned(child: &mut Child) {
    let pid = child.id();
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: a child is spawned into a new process group whose PGID equals
        // its PID. Negative PID targets only that owned process group.
        unsafe {
            libc::kill(-pid, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                let _ = child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        // SAFETY: same owned process-group identity as above.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(unix))]
fn terminate_owned(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
struct ReadyEndpoint {
    host_header: String,
    address: SocketAddr,
    target: String,
}

#[cfg(unix)]
impl ReadyEndpoint {
    fn parse(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|_| "Configured readiness URL is invalid")?;
        if url.scheme() != "http"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err("Configured readiness URL is no longer a safe loopback HTTP URL".into());
        }
        let port = url
            .port()
            .ok_or("Configured readiness URL lost its explicit port")?;
        let ip = match url.host() {
            Some(Host::Ipv4(ip)) if ip.is_loopback() => IpAddr::V4(ip),
            Some(Host::Ipv6(ip)) if ip.is_loopback() => IpAddr::V6(ip),
            _ => return Err("Configured readiness URL is no longer loopback-only".into()),
        };
        let mut target = url.path().to_owned();
        if target.is_empty() {
            target.push('/');
        }
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        if target.len() > 512 {
            return Err("Configured readiness path is too long".into());
        }
        Ok(Self {
            host_header: format!("{}:{port}", url.host_str().unwrap_or("127.0.0.1")),
            address: SocketAddr::new(ip, port),
            target,
        })
    }

    fn ready(&self) -> Result<bool, String> {
        let Ok(mut stream) = TcpStream::connect_timeout(&self.address, CONNECT_TIMEOUT) else {
            return Ok(false);
        };
        let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            self.target, self.host_header
        );
        if stream.write_all(request.as_bytes()).is_err() {
            return Ok(false);
        }
        let mut head = [0u8; MAX_HTTP_HEAD];
        let read = match stream.read(&mut head) {
            Ok(read) => read,
            Err(_) => return Ok(false),
        };
        let first = String::from_utf8_lossy(&head[..read]);
        let Some(status) = first.lines().next() else {
            return Ok(false);
        };
        let code = status
            .split_whitespace()
            .nth(1)
            .and_then(|value| value.parse::<u16>().ok());
        Ok(code.is_some_and(|code| (200..400).contains(&code)))
    }
}

#[cfg(all(test, unix))]
pub(crate) fn test_readiness_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback fixture");
    let port = listener.local_addr().expect("fixture address").port();
    listener
        .set_nonblocking(true)
        .expect("nonblocking loopback fixture");
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.write_all(
                        b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return,
            }
        }
    });
    port
}

#[cfg(all(test, unix))]
pub(crate) fn test_sleep_argv() -> Vec<String> {
    vec![
        "python3".into(),
        "-c".into(),
        "import time; time.sleep(30)".into(),
    ]
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Project, ProjectTask) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let project = Project {
            id: Uuid::new_v4(),
            name: "Demo".into(),
            root: root.canonicalize().unwrap(),
            aliases: vec![],
            git_common_dir: None,
        };
        let port = test_readiness_port();
        let task = ProjectTask {
            project_id: project.id,
            id: "dev".into(),
            name: "Development server".into(),
            argv: test_sleep_argv(),
            readiness: Some(format!("http://127.0.0.1:{port}/")),
        };
        (temp, project, task)
    }

    #[test]
    fn owned_server_becomes_ready_and_explicit_stop_reaps_it() {
        let (_temp, project, task) = fixture();
        let manager = Manager::default();
        let executable = Manager::prepare(&project, &task).unwrap();
        let started = manager
            .start(&project, &task, &executable, &Cancellation::default())
            .unwrap();
        assert_eq!(started.project_id, project.id);
        assert!(manager.running(project.id, "dev").is_some());
        assert!(manager.stop(project.id, "dev").unwrap());
        assert!(manager.running(project.id, "dev").is_none());
    }

    #[test]
    fn cancelled_start_never_leaves_an_owned_process() {
        let (_temp, project, task) = fixture();
        let manager = Manager::default();
        let executable = Manager::prepare(&project, &task).unwrap();
        let stop = Cancellation::default();
        stop.request();
        assert!(manager.start(&project, &task, &executable, &stop).is_err());
        assert!(manager.running(project.id, "dev").is_none());
    }

    #[test]
    fn stop_during_readiness_kills_the_owned_process_group() {
        let (_temp, project, mut task) = fixture();
        task.readiness = Some("http://127.0.0.1:1/".into());
        let manager = Manager::default();
        let executable = Manager::prepare(&project, &task).unwrap();
        let stop = Cancellation::default();
        let request = stop.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            request.request();
        });
        let error = manager
            .start(&project, &task, &executable, &stop)
            .unwrap_err();
        thread.join().unwrap();
        assert!(error.contains("Stopped"), "{error}");
        assert!(manager.running(project.id, "dev").is_none());
    }

    #[test]
    fn executable_identity_is_rechecked() {
        let (_temp, project, task) = fixture();
        let executable = Manager::prepare(&project, &task).unwrap();
        assert!(executable.recheck("python3").is_ok());
        assert!(
            executable
                .recheck("definitely-not-a-real-x-program")
                .is_err()
        );
    }
}

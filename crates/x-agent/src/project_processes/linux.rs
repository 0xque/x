//! Linux-only owned project processes. The peer socket, not an arbitrary
//! HTTP response at the same port, establishes the readiness proof.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use url::{Host, Url};
use uuid::Uuid;

use super::{ExecutableKey, Started};
use crate::cancellation::Cancellation;
use crate::harness::process::ProjectGroup;
use crate::project_tasks::{self, ProjectTask};
use crate::projects::Project;

mod peer;

const READY_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const POLL: Duration = Duration::from_millis(100);
const MAX_HTTP_HEAD: usize = 1024;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    project: Uuid,
    task: String,
}

struct Running {
    child: ProjectGroup,
    proof: Started,
}

#[derive(Default)]
pub struct Manager {
    running: Mutex<HashMap<Key, Running>>,
    starting: Mutex<HashSet<Key>>,
}

struct Reservation<'a> {
    starting: &'a Mutex<HashSet<Key>>,
    key: Key,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if let Ok(mut starting) = self.starting.lock() {
            starting.remove(&self.key);
        }
    }
}

impl Manager {
    pub fn prepare(project: &Project, task: &ProjectTask) -> Result<ExecutableKey, String> {
        project_tasks::validate_task(task)?;
        if project.id != task.project_id {
            return Err("Configured task is not owned by the reviewed project".into());
        }
        ReadyEndpoint::parse(
            task.readiness
                .as_deref()
                .ok_or("Long-running project tasks require a configured loopback readiness URL")?,
        )?;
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
        project_tasks::validate_task(task)?;
        if project.id != task.project_id {
            return Err("Configured task changed projects after review".into());
        }
        executable.recheck(&task.argv[0])?;
        let readiness = task
            .readiness
            .as_deref()
            .ok_or("Long-running project task has no readiness URL")?;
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
        let _reservation = {
            let mut starting = self
                .starting
                .lock()
                .map_err(|_| "Project process storage is unavailable")?;
            if !starting.insert(key.clone()) {
                return Err("That project task is already starting".into());
            }
            Reservation {
                starting: &self.starting,
                key: key.clone(),
            }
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

        // Do not dispatch a duplicate server or send HTTP to a preexisting
        // service. A successful connection after spawn also needs peer proof.
        match TcpStream::connect_timeout(&endpoint.address, CONNECT_TIMEOUT) {
            Ok(_) => return Err("The configured readiness endpoint is already occupied".into()),
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => {}
            Err(_) => return Err("Could not establish that the readiness endpoint is free".into()),
        }
        stop.check()?;
        let mut command = Command::new(executable.path());
        command
            .args(&task.argv[1..])
            .current_dir(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = ProjectGroup::spawn(&mut command, stop)
            .map_err(|error| format!("Could not start configured project task: {error}"))?;
        let pid = child.pid();
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            stop.check()?;
            if child.exited()? {
                return Err("Configured project task exited before loopback readiness".into());
            }
            if endpoint.ready(pid, stop)? {
                break;
            }
            if Instant::now() >= deadline {
                return Err("Configured project task did not become ready in 20 seconds".into());
            }
            std::thread::sleep(POLL);
        }
        stop.check()?;
        if child.exited()? {
            return Err("Configured project task exited during readiness verification".into());
        }
        let started = Started {
            project_id: project.id,
            task_id: task.id.clone(),
            readiness: readiness.to_owned(),
            pid,
            instance: Uuid::new_v4(),
        };
        let mut running = self
            .running
            .lock()
            .map_err(|_| "Project process storage is unavailable")?;
        if running.contains_key(&key) {
            return Err("That project task is already running".into());
        }
        stop.check()?;
        running.insert(
            key,
            Running {
                child,
                proof: started.clone(),
            },
        );
        Ok(started)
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
        // The shared group guard retains the unreaped leader until native
        // group closure is confirmed, including surviving descendants.
        Ok(running.remove(&key).is_some())
    }

    pub fn running(&self, project: Uuid, task: &str) -> Option<Started> {
        let mut running = self.running.lock().ok()?;
        reap_finished(&mut running);
        running
            .get(&Key {
                project,
                task: task.to_owned(),
            })
            .map(|entry| entry.proof.clone())
    }

    pub fn is_running(&self, expected: &Started) -> bool {
        self.running(expected.project_id, &expected.task_id)
            .as_ref()
            == Some(expected)
    }

    /// Hold the exact owned-process record through the fresh probe and browser
    /// dispatch, so another X operation cannot stop/replace the task in between.
    pub(crate) fn with_live_endpoint<T>(
        &self,
        expected: &Started,
        stop: &Cancellation,
        dispatch: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        stop.check()?;
        let mut running = self
            .running
            .lock()
            .map_err(|_| "Project process storage is unavailable")?;
        let entry = running
            .get_mut(&Key {
                project: expected.project_id,
                task: expected.task_id.clone(),
            })
            .filter(|entry| entry.proof == *expected)
            .ok_or("The exact project task is no longer owned by X")?;
        let endpoint = ReadyEndpoint::parse(&expected.readiness)?;
        if entry.child.exited()? || !endpoint.ready(expected.pid, stop)? || entry.child.exited()? {
            return Err("The owned project task no longer proves its readiness endpoint".into());
        }
        stop.check()?;
        dispatch()
    }
}

fn reap_finished(running: &mut HashMap<Key, Running>) {
    // Never reap the leader directly. Dropping the guard proves native group
    // closure first, including the case where only descendants remain alive.
    running.retain(|_, process| matches!(process.child.exited(), Ok(false)));
}

struct ReadyEndpoint {
    host_header: String,
    address: SocketAddr,
    target: String,
}

impl ReadyEndpoint {
    fn parse(raw: &str) -> Result<Self, String> {
        crate::tools::safe_loopback_url(raw)?;
        let url = Url::parse(raw).map_err(|_| "Configured readiness URL is invalid")?;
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
            host_header: SocketAddr::new(ip, port).to_string(),
            address: SocketAddr::new(ip, port),
            target,
        })
    }

    fn ready(&self, pid: u32, stop: &Cancellation) -> Result<bool, String> {
        stop.check()?;
        let Ok(mut stream) = TcpStream::connect_timeout(&self.address, CONNECT_TIMEOUT) else {
            return Ok(false);
        };
        // Establish the reverse tuple's accepted socket owner BEFORE sending
        // any HTTP bytes. If /proc is inaccessible or inconclusive, fail closed.
        if !peer::owned_peer(&stream, pid, stop)? {
            return Err(
                "The readiness connection was not proved to belong to the owned task".into(),
            );
        }
        stop.check()?;
        stream
            .set_read_timeout(Some(CONNECT_TIMEOUT))
            .and_then(|_| stream.set_write_timeout(Some(CONNECT_TIMEOUT)))
            .map_err(|_| "Could not set bounded readiness I/O timeouts")?;
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            self.target, self.host_header
        );
        if stream.write_all(request.as_bytes()).is_err() {
            return Ok(false);
        }
        // Read a complete, bounded status line rather than accepting a
        // numeric token in arbitrary bytes. Do not follow redirects.
        let mut head = [0u8; MAX_HTTP_HEAD];
        let mut used = 0;
        let deadline = Instant::now() + CONNECT_TIMEOUT;
        while used < head.len() && Instant::now() < deadline {
            stop.check()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            stream
                .set_read_timeout(Some(remaining))
                .map_err(|_| "Could not bound readiness response")?;
            match stream.read(&mut head[used..]) {
                Ok(0) | Err(_) => break,
                Ok(read) => used += read,
            }
            if let Some(end) = head[..used].windows(2).position(|pair| pair == b"\r\n") {
                let Ok(line) = std::str::from_utf8(&head[..end]) else {
                    return Ok(false);
                };
                let mut fields = line.split(' ');
                let version = fields.next();
                let code = fields.next();
                return Ok(matches!(version, Some("HTTP/1.0" | "HTTP/1.1"))
                    && code.is_some_and(|code| {
                        code.len() == 3
                            && code
                                .parse::<u16>()
                                .is_ok_and(|code| (200..400).contains(&code))
                    }));
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
pub(crate) fn test_readiness_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("allocate test port")
        .local_addr()
        .expect("test address")
        .port()
}

#[cfg(test)]
pub(crate) fn test_server_argv(port: u16) -> Vec<String> {
    vec![
        "python3".into(),
        "-m".into(),
        "http.server".into(),
        port.to_string(),
        "--bind".into(),
        "127.0.0.1".into(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::net::TcpListener;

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
            argv: test_server_argv(port),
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
        assert!(manager.is_running(&started));
        let mut stale = started.clone();
        stale.instance = Uuid::new_v4();
        assert!(!manager.is_running(&stale));
        assert!(
            manager
                .with_live_endpoint(
                    &stale,
                    &Cancellation::default(),
                    || -> Result<(), String> {
                        panic!("different ownership generation must not dispatch")
                    }
                )
                .is_err()
        );
        manager
            .with_live_endpoint(&started, &Cancellation::default(), || Ok(()))
            .unwrap();
        assert!(manager.stop(project.id, "dev").unwrap());
        assert!(!manager.is_running(&started));
        assert!(
            manager
                .with_live_endpoint(
                    &started,
                    &Cancellation::default(),
                    || -> Result<(), String> { panic!("stale proof must not dispatch") }
                )
                .is_err()
        );
    }

    #[test]
    fn preexisting_foreign_listener_refuses_before_spawn() {
        let (_temp, project, mut task) = fixture();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        task.readiness = Some(format!("http://{}/", listener.local_addr().unwrap()));
        let manager = Manager::default();
        let executable = Manager::prepare(&project, &task).unwrap();
        let error = manager
            .start(&project, &task, &executable, &Cancellation::default())
            .unwrap_err();
        assert!(error.contains("already occupied"), "{error}");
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
        task.argv = vec![
            "python3".into(),
            "-c".into(),
            "import time; time.sleep(30)".into(),
        ];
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

//! Owner-local named timers with bounded, atomically persisted expiry receipts.

use std::collections::HashSet;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cancellation::Cancellation;

const FORMAT_VERSION: u8 = 2;
const MAX_RECORDS: usize = 64;
const MAX_RUNNING: usize = 32;
const MAX_BYTES: u64 = 64 * 1024;
const MAX_SECONDS: u32 = 86_400;
const STATE: &str = "timers.json";
const LOCK: &str = "timers.lock";

/// Only the deterministic local router constructs these requests.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Command {
    Start { name: String, seconds: u32 },
    List,
    Inbox,
    MarkSeen,
    Cancel { name: String },
}

impl Command {
    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Start { name, seconds } => {
                validate_name(name)?;
                if !(1..=MAX_SECONDS).contains(seconds) {
                    return Err("Timer duration must be 1 second to 24 hours".into());
                }
            }
            Self::Cancel { name } => validate_name(name)?,
            Self::List | Self::Inbox | Self::MarkSeen => (),
        }
        Ok(())
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Start { name, seconds } => {
                format!("Start timer {name:?} for {}", duration(*seconds as u64))
            }
            Self::List => "List timers".into(),
            Self::Inbox => "List elapsed timers".into(),
            Self::MarkSeen => "Mark elapsed timers seen".into(),
            Self::Cancel { name } => format!("Cancel timer {name:?}"),
        }
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.chars().count() > 48
        || !name.chars().any(char::is_alphanumeric)
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        || name.split_whitespace().collect::<Vec<_>>().join(" ") != name
    {
        return Err(
            "Enter a timer name of 1–48 letters, numbers, spaces, dashes or underscores".into(),
        );
    }
    Ok(())
}

pub(crate) fn now_ms() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| u64::try_from(time.as_millis()).ok())
        .ok_or_else(|| "The system clock is unavailable for local timers".into())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Running,
    Due,
    Reported,
    Seen,
}

impl State {
    fn unseen(self) -> bool {
        matches!(self, Self::Due | Self::Reported)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Timer {
    id: Uuid,
    name: String,
    deadline_ms: u64,
    state: State,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    version: u8,
    timers: Vec<Timer>,
}

impl Data {
    fn empty() -> Self {
        Self {
            version: FORMAT_VERSION,
            timers: Vec::new(),
        }
    }

    fn mark_due(&mut self, now: u64) {
        for timer in &mut self.timers {
            if timer.state == State::Running && timer.deadline_ms <= now {
                timer.state = State::Due;
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct Receipt {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) deadline_ms: u64,
}

#[derive(Clone)]
pub(crate) struct Store {
    directory: PathBuf,
}

impl Store {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub(crate) fn running_id(&self, name: &str, now: u64) -> Result<Uuid, String> {
        validate_name(name)?;
        let key = name.to_lowercase();
        self.read()?
            .timers
            .iter()
            .find(|timer| {
                timer.state == State::Running
                    && timer.deadline_ms > now
                    && timer.name.to_lowercase() == key
            })
            .map(|timer| timer.id)
            .ok_or_else(|| format!("No running timer named {name:?}"))
    }

    pub(crate) fn start(
        &self,
        name: &str,
        seconds: u32,
        stop: &Cancellation,
    ) -> Result<(), String> {
        Command::Start {
            name: name.to_owned(),
            seconds,
        }
        .validate()?;
        self.update(stop, |data, now| {
            let running = data
                .timers
                .iter()
                .filter(|timer| timer.state == State::Running);
            let key = name.to_lowercase();
            if running
                .clone()
                .any(|timer| timer.name.to_lowercase() == key)
            {
                return Err(format!("A timer named {name:?} is already running"));
            }
            if running.count() >= MAX_RUNNING {
                return Err("Too many running timers".into());
            }
            if data.timers.len() >= MAX_RECORDS {
                let index = data
                    .timers
                    .iter()
                    .position(|timer| timer.state == State::Seen)
                    .ok_or(
                        "Timer storage is full. Review and mark elapsed timers seen to make room.",
                    )?;
                data.timers.remove(index);
            }
            let deadline_ms = now
                .checked_add(u64::from(seconds) * 1000)
                .ok_or("Timer deadline is out of range")?;
            data.timers.push(Timer {
                id: Uuid::new_v4(),
                name: name.into(),
                deadline_ms,
                state: State::Running,
            });
            Ok(())
        })
    }

    pub(crate) fn cancel(&self, id: Uuid, stop: &Cancellation) -> Result<(), String> {
        self.update(stop, |data, _| {
            let index = data
                .timers
                .iter()
                .position(|timer| timer.id == id && timer.state == State::Running)
                .ok_or("The reviewed timer has already ended or changed")?;
            data.timers.remove(index);
            Ok(())
        })
    }

    pub(crate) fn list(&self, now: u64) -> Result<String, String> {
        let mut data = self.read()?;
        data.mark_due(now);
        data.timers
            .sort_by_key(|timer| (timer.state != State::Running, timer.deadline_ms));
        if data.timers.is_empty() {
            return Ok("No local timers".into());
        }
        Ok(data
            .timers
            .iter()
            .map(|timer| {
                if timer.state == State::Running {
                    let seconds = (timer.deadline_ms - now).div_ceil(1000);
                    format!("{} · {} left", timer.name, duration(seconds))
                } else if timer.state == State::Seen {
                    format!("{} · elapsed, seen", timer.name)
                } else {
                    format!("{} · elapsed", timer.name)
                }
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    pub(crate) fn inbox(&self, now: u64) -> Result<Vec<Receipt>, String> {
        let mut data = self.read()?;
        data.mark_due(now);
        let mut receipts: Vec<_> = data
            .timers
            .into_iter()
            .filter(|timer| timer.state.unseen())
            .map(|timer| Receipt {
                id: timer.id,
                name: timer.name,
                deadline_ms: timer.deadline_ms,
            })
            .collect();
        receipts.sort_by_key(|receipt| std::cmp::Reverse(receipt.deadline_ms));
        Ok(receipts)
    }

    pub(crate) fn mark_seen(
        &self,
        receipts: &[Receipt],
        stop: &Cancellation,
    ) -> Result<(), String> {
        self.update(stop, |data, _| {
            if receipts.is_empty()
                || receipts.iter().any(|receipt| {
                    !data.timers.iter().any(|timer| {
                        timer.id == receipt.id
                            && timer.name == receipt.name
                            && timer.deadline_ms == receipt.deadline_ms
                            && timer.state.unseen()
                    })
                })
            {
                return Err(
                    "The reviewed timer inbox changed. Review the current inbox again.".into(),
                );
            }
            for timer in &mut data.timers {
                if receipts.iter().any(|receipt| receipt.id == timer.id) {
                    timer.state = State::Seen;
                }
            }
            Ok(())
        })
    }

    /// Persist expiry before returning a content-free notice count. A desktop
    /// notice is distinct from the owner's explicit inbox acknowledgement.
    pub(crate) fn take_due(&self) -> Result<usize, String> {
        let now = now_ms()?;
        if !self.read()?.timers.iter().any(|timer| {
            timer.state == State::Due || timer.state == State::Running && timer.deadline_ms <= now
        }) {
            return Ok(0);
        }
        self.update(&Cancellation::default(), |data, _| {
            let mut newly_elapsed = 0;
            for timer in &mut data.timers {
                if timer.state == State::Due {
                    timer.state = State::Reported;
                    newly_elapsed += 1;
                }
            }
            Ok(newly_elapsed)
        })
    }

    fn read(&self) -> Result<Data, String> {
        if !self.check_directory()? {
            return Ok(Data::empty());
        }
        let file = match open_file(&self.directory.join(STATE), false) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Data::empty()),
            Err(error) => return Err(format!("Cannot open timer state: {error}")),
        };
        let mut data = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|error| format!("Cannot read timer state: {error}"))?;
        if data.len() as u64 > MAX_BYTES {
            return Err("Timer state is too large".into());
        }
        let state: Data = serde_json::from_slice(&data).map_err(|_| "Cannot decode timer state")?;
        let mut ids = HashSet::new();
        let mut running = HashSet::new();
        if !matches!(state.version, 1 | FORMAT_VERSION) || state.timers.len() > MAX_RECORDS {
            return Err("Unsupported timer state".into());
        }
        for timer in &state.timers {
            validate_name(&timer.name)?;
            if state.version == 1 && timer.state == State::Seen
                || timer.id.is_nil()
                || timer.deadline_ms == 0
                || !ids.insert(timer.id)
                || timer.state == State::Running && !running.insert(timer.name.to_lowercase())
            {
                return Err("Timer state has an invalid or duplicate record".into());
            }
        }
        if running.len() > MAX_RUNNING {
            return Err("Timer state has too many running timers".into());
        }
        Ok(state)
    }

    fn check_directory(&self) -> Result<bool, String> {
        let meta = match fs::symlink_metadata(&self.directory) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(format!("Cannot open timer directory: {error}")),
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err("Timer storage requires an ordinary private directory".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err("Timer directory must be owner-only".into());
            }
        }
        Ok(true)
    }

    fn update<T>(
        &self,
        stop: &Cancellation,
        edit: impl FnOnce(&mut Data, u64) -> Result<T, String>,
    ) -> Result<T, String> {
        stop.check()?;
        if !self.check_directory()? {
            let mut dir = DirBuilder::new();
            dir.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                dir.mode(0o700);
            }
            dir.create(&self.directory)
                .map_err(|error| format!("Cannot create timer storage: {error}"))?;
            self.check_directory()?;
        }
        let lock = open_file(&self.directory.join(LOCK), true)
            .map_err(|error| format!("Cannot open timer lock: {error}"))?;
        let started = Instant::now();
        loop {
            stop.check()?;
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock)
                    if started.elapsed() < Duration::from_millis(250) =>
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(fs::TryLockError::WouldBlock) => return Err("Timer storage is busy".into()),
                Err(fs::TryLockError::Error(error)) => {
                    return Err(format!("Cannot lock timer storage: {error}"));
                }
            }
        }
        let result: Result<T, String> = (|| {
            let before = self.read()?;
            let mut data = before.clone();
            let now = now_ms()?;
            data.mark_due(now);
            let value = edit(&mut data, now)?;
            stop.check()?;
            if data != before {
                data.version = FORMAT_VERSION;
                self.write(&data, stop)?;
                if self.read()? != data {
                    return Err("Could not verify the saved timer state".into());
                }
            }
            Ok(value)
        })();
        // Release before returning even if a concurrently spawned child briefly
        // inherits the close-on-exec descriptor.
        let unlocked = lock.unlock();
        let value = result?;
        unlocked.map_err(|error| format!("Cannot unlock timer storage: {error}"))?;
        Ok(value)
    }

    fn write(&self, data: &Data, stop: &Cancellation) -> Result<(), String> {
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)
            .map_err(|error| format!("Cannot stage timer state: {error}"))?;
        serde_json::to_writer(&mut file, data).map_err(|_| "Cannot encode timer state")?;
        file.flush()
            .and_then(|_| file.as_file().sync_all())
            .map_err(|error| format!("Cannot save timer state: {error}"))?;
        stop.check()?;
        file.persist(self.directory.join(STATE))
            .map_err(|_| "Cannot publish timer state")?;
        #[cfg(unix)]
        File::open(&self.directory)
            .and_then(|dir| dir.sync_all())
            .map_err(|error| format!("Cannot sync timer directory: {error}"))?;
        Ok(())
    }
}

fn open_file(path: &Path, create: bool) -> io::Result<File> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other("Expected a regular timer file"));
        }
        Ok(_) => (),
        Err(error) if create && error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    let mut options = OpenOptions::new();
    options.read(true).write(create).create(create);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Expected a regular timer file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other("Timer files must be owner-only"));
        }
    }
    Ok(file)
}

pub(crate) fn format_inbox(receipts: &[Receipt], now: u64) -> String {
    if receipts.is_empty() {
        return "No unseen elapsed timers".into();
    }
    receipts
        .iter()
        .map(|receipt| {
            let elapsed = now.saturating_sub(receipt.deadline_ms) / 1000;
            format!("{} · elapsed {} ago", receipt.name, duration(elapsed))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes == 0 {
        format!("{seconds}s")
    } else {
        format!("{minutes}m {}s", seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_reported_records_are_unseen_and_only_seen_history_can_make_room() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("timers"));
        let stop = Cancellation::default();
        store.start("seed", 600, &stop).unwrap();
        let now = now_ms().unwrap();
        let legacy = Data {
            version: 1,
            timers: (0..MAX_RECORDS)
                .map(|index| Timer {
                    id: Uuid::new_v4(),
                    name: format!("notice {index}"),
                    deadline_ms: now - 1,
                    state: State::Reported,
                })
                .collect(),
        };
        store.write(&legacy, &stop).unwrap();
        let receipts = store.inbox(now).unwrap();
        assert_eq!(receipts.len(), MAX_RECORDS);
        assert_eq!(store.read().unwrap().version, 1);
        assert!(
            store
                .start("new", 60, &stop)
                .unwrap_err()
                .contains("storage is full")
        );
        assert_eq!(store.inbox(now).unwrap().len(), MAX_RECORDS);
        store.mark_seen(&receipts[..1], &stop).unwrap();
        assert_eq!(store.read().unwrap().version, FORMAT_VERSION);
        assert!(store.mark_seen(&receipts, &stop).is_err());
        let remaining = store.inbox(now).unwrap();
        assert_eq!(remaining.len(), MAX_RECORDS - 1);
        store.start("new", 60, &stop).unwrap();
        assert_eq!(store.inbox(now).unwrap().len(), MAX_RECORDS - 1);
        assert!(store.list(now).unwrap().contains("new"));
    }

    #[test]
    fn stop_and_a_contended_lock_preserve_the_existing_timer() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("timers"));
        let stop = Cancellation::default();
        store.start("tea", 600, &stop).unwrap();
        let id = store.running_id("tea", now_ms().unwrap()).unwrap();
        let lock = open_file(&store.directory.join(LOCK), true).unwrap();
        lock.try_lock().unwrap();
        assert_eq!(
            store.cancel(id, &stop).unwrap_err(),
            "Timer storage is busy"
        );
        lock.unlock().unwrap();
        stop.request();
        assert!(store.cancel(id, &stop).is_err());
        assert_eq!(store.running_id("tea", now_ms().unwrap()).unwrap(), id);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_state_is_refused_without_reading_or_replacing_the_target() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("timers"));
        let stop = Cancellation::default();
        store.start("tea", 600, &stop).unwrap();
        let file = store.directory.join(STATE);
        let outside = temp.path().join("unrelated");
        fs::rename(&file, &outside).unwrap();
        let before = fs::read(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, &file).unwrap();
        assert!(store.list(now_ms().unwrap()).is_err());
        assert!(store.start("coffee", 60, &stop).is_err());
        assert_eq!(fs::read(&outside).unwrap(), before);
        assert!(
            fs::symlink_metadata(&file)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn corrupt_state_fails_closed_and_writes_are_bounded() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("timers"));
        let stop = Cancellation::default();
        for n in 0..MAX_RUNNING {
            store.start(&format!("timer {n}"), 600, &stop).unwrap();
        }
        assert!(store.start("one more", 60, &stop).is_err());
        assert_eq!(store.read().unwrap().timers.len(), MAX_RUNNING);
        let invalid = b"invalid timer registry";
        fs::write(store.directory.join(STATE), invalid).unwrap();
        assert!(store.start("coffee", 60, &stop).is_err());
        assert_eq!(fs::read(store.directory.join(STATE)).unwrap(), invalid);
    }
}

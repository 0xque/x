//! Resolve only the reviewed descendants of home and hold their descriptors.
//! Files are opened for data only after review and an exact identity check.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::*;

const MAX_SCAN: usize = 512;
const MAX_RESULTS: usize = 40;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const CHUNK: usize = 16 * 1024;

#[repr(C)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

fn metadata_at(parent: &File, relative: &Path, flags: i32) -> io::Result<File> {
    let path = CString::new(relative.as_os_str().as_bytes())?;
    let how = OpenHow {
        flags: (flags | libc::O_CLOEXEC) as u64,
        mode: 0,
        resolve: libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV,
    };
    // The NUL-terminated path and the initialized Linux open_how ABI live
    // through the call, and a successful return transfers one owned fd.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            parent.as_raw_fd(),
            path.as_ptr(),
            &how as *const OpenHow,
            std::mem::size_of::<OpenHow>(),
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat2 returned a fresh fd which we have not otherwise owned.
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

fn home_fd(home: &Path) -> Result<File, String> {
    if !home.is_absolute() {
        return Err("The configured home folder is unavailable".into());
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(home)
        .map_err(|error| format!("Cannot bind the configured home folder: {error}"))
}

fn proc_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn metadata(file: &File) -> Result<Metadata, String> {
    file.metadata()
        .map_err(|error| format!("Cannot verify local metadata: {error}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Id {
    device: u64,
    inode: u64,
}

impl From<&Metadata> for Id {
    fn from(data: &Metadata) -> Self {
        Self {
            device: data.dev(),
            inode: data.ino(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    id: Id,
    len: u64,
    mode: u32,
    links: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

impl From<&Metadata> for Stamp {
    fn from(data: &Metadata) -> Self {
        Self {
            id: data.into(),
            len: data.len(),
            mode: data.mode(),
            links: data.nlink(),
            changed: (data.ctime(), data.ctime_nsec()),
            modified: (data.mtime(), data.mtime_nsec()),
        }
    }
}

#[derive(Clone)]
struct BoundFolder {
    target: Folder,
    root: Arc<File>,
    fd: Arc<File>,
    identity: Id,
}

impl BoundFolder {
    fn bind(home: &File, target: &Folder) -> Result<Self, String> {
        let relative = target.relative();
        let flags = libc::O_PATH | libc::O_DIRECTORY;
        let root = metadata_at(home, Path::new(target.root.label()), flags)
            .map_err(|error| format!("Cannot safely resolve {relative:?}: {error}"))?;
        let root = Arc::new(root);
        let fd = match &target.child {
            Some(child) => Arc::new(
                metadata_at(&root, Path::new(child), flags)
                    .map_err(|error| format!("Cannot safely resolve {relative:?}: {error}"))?,
            ),
            None => root.clone(),
        };
        let identity = Id::from(&metadata(&fd)?);
        Ok(Self {
            target: target.clone(),
            root,
            fd,
            identity,
        })
    }

    fn same_scope(&self, other: &Self) -> Result<bool, String> {
        Ok(other.identity == self.identity
            && Id::from(&metadata(&other.root)?) == Id::from(&metadata(&self.root)?))
    }

    fn check(&self, home: &File) -> Result<(), String> {
        if !self.same_scope(&Self::bind(home, &self.target)?)? {
            return Err("The exact reviewed folder changed. Review it again.".into());
        }
        Ok(())
    }

    fn inventory(&self, stop: &Cancellation) -> Result<Inventory, String> {
        let folder_stamp = Stamp::from(&metadata(&self.fd)?);
        let mut files = BTreeMap::new();
        let entries = fs::read_dir(proc_path(&self.fd))
            .map_err(|error| format!("Cannot read the reviewed folder: {error}"))?;
        for (index, entry) in entries.enumerate() {
            stop.check()?;
            if index >= MAX_SCAN {
                return Err(
                    "This folder has more than 512 entries. Choose a smaller folder.".into(),
                );
            }
            let entry = entry.map_err(|error| format!("Cannot read a folder entry: {error}"))?;
            let leaf = entry.file_name();
            let Some(name) = leaf.to_str().filter(|name| validate_name(name).is_ok()) else {
                continue;
            };
            let file = match metadata_at(&self.fd, Path::new(name), libc::O_PATH) {
                Ok(file) => file,
                Err(error) if matches!(error.raw_os_error(), Some(libc::ELOOP | libc::EXDEV)) => {
                    continue;
                }
                Err(error) => return Err(format!("Cannot safely inspect a folder entry: {error}")),
            };
            let data = metadata(&file)?;
            if ordinary(&data) {
                files.insert(name.to_owned(), Stamp::from(&data));
                if files.len() > MAX_RESULTS {
                    return Err(
                        "This folder has more than 40 eligible documents. Choose a smaller folder."
                            .into(),
                    );
                }
            }
        }
        Ok(Inventory {
            folder_stamp,
            files,
        })
    }
}

struct Inventory {
    folder_stamp: Stamp,
    files: BTreeMap<String, Stamp>,
}

impl Inventory {
    fn check(&self, folder: &BoundFolder, home: &File, stop: &Cancellation) -> Result<(), String> {
        for (name, stamp) in &self.files {
            stop.check()?;
            let file = metadata_at(&folder.fd, Path::new(name), libc::O_PATH)
                .map_err(|error| format!("Cannot recheck a reviewed folder entry: {error}"))?;
            if Stamp::from(&metadata(&file)?) != *stamp {
                return Err("A document changed during inventory. Review the folder again.".into());
            }
        }
        if Stamp::from(&metadata(&folder.fd)?) != self.folder_stamp {
            return Err("The folder entries changed during inventory. Review it again.".into());
        }
        folder.check(home)
    }

    fn list(&self) -> String {
        if self.files.is_empty() {
            return "No eligible documents in the reviewed folder".into();
        }
        self.files
            .iter()
            .map(|(name, stamp)| format!("{name:?} · {} bytes", stamp.len))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn compare_inventories(left: &Inventory, right: &Inventory, folders: (&Folder, &Folder)) -> String {
    let mut differences = Vec::new();
    let mut same_size = 0;
    let names = left
        .files
        .keys()
        .chain(right.files.keys())
        .collect::<BTreeSet<_>>();
    for name in names {
        match (left.files.get(name), right.files.get(name)) {
            (Some(l), Some(r)) if l.len == r.len => same_size += 1,
            (Some(l), Some(r)) => differences.push(format!(
                "Different sizes · {name:?} · {} bytes in the first folder, {} bytes in the second",
                l.len, r.len
            )),
            (Some(stamp), None) => differences.push(format!(
                "Only in {:?} · {name:?} · {} bytes",
                folders.0.relative(),
                stamp.len
            )),
            (None, Some(stamp)) => differences.push(format!(
                "Only in {:?} · {name:?} · {} bytes",
                folders.1.relative(),
                stamp.len
            )),
            (None, None) => unreachable!("each name came from at least one inventory"),
        }
    }
    let mut result = format!(
        "Compared names and byte sizes only. {same_size} eligible document name(s) have the same size."
    );
    if differences.is_empty() {
        result.push_str("\nNo name or size differences among eligible documents.");
    } else {
        result.push('\n');
        result.push_str(&differences.join("\n"));
    }
    result
}

fn ordinary(data: &Metadata) -> bool {
    data.is_file() && data.mode() & 0o111 == 0 && data.nlink() == 1
}

#[derive(Clone)]
struct BoundFile {
    target: Document,
    folder: BoundFolder,
    fd: Arc<File>,
    stamp: Stamp,
}

impl BoundFile {
    fn bind(home: &File, target: &Document) -> Result<Self, String> {
        let folder = BoundFolder::bind(home, &target.folder)?;
        let file = metadata_at(&folder.fd, Path::new(&target.name), libc::O_PATH)
            .map_err(|error| format!("Cannot safely resolve {}: {error}", target.label()))?;
        let data = metadata(&file)?;
        if !ordinary(&data) {
            return Err("Choose an ordinary nonexecutable document with exactly one link".into());
        }
        if data.len() > MAX_BYTES {
            return Err("Document content checks are limited to 16 MiB per file".into());
        }
        Ok(Self {
            target: target.clone(),
            folder,
            fd: Arc::new(file),
            stamp: Stamp::from(&data),
        })
    }

    fn check(&self, home: &File) -> Result<(), String> {
        let current = Self::bind(home, &self.target)?;
        if !self.folder.same_scope(&current.folder)?
            || current.stamp != self.stamp
            || Stamp::from(&metadata(&self.fd)?) != self.stamp
        {
            return Err("The exact reviewed document changed. Review it again.".into());
        }
        Ok(())
    }

    fn reader(&self) -> Result<File, String> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(proc_path(&self.fd))
            .map_err(|error| format!("Cannot read the reviewed document: {error}"))?;
        if Stamp::from(&metadata(&file)?) != self.stamp {
            return Err("The reviewed document changed before reading".into());
        }
        Ok(file)
    }
}

#[derive(Clone)]
enum Plan {
    List(BoundFolder),
    Hash {
        file: BoundFile,
        expected: Option<String>,
    },
    Compare {
        left: BoundFile,
        right: BoundFile,
    },
    CompareFolders {
        left: BoundFolder,
        right: BoundFolder,
    },
}

#[derive(Clone)]
pub(crate) struct Review {
    home: Arc<File>,
    plan: Plan,
}

impl Review {
    pub(crate) fn prepare(command: &Command, home: &Path) -> Result<Self, String> {
        command.validate()?;
        let home = home_fd(home)?;
        let plan = match command {
            Command::List { folder } => Plan::List(BoundFolder::bind(&home, folder)?),
            Command::Checksum { file } => Plan::Hash {
                file: BoundFile::bind(&home, file)?,
                expected: None,
            },
            Command::Verify { file, expected } => Plan::Hash {
                file: BoundFile::bind(&home, file)?,
                expected: Some(expected.to_ascii_lowercase()),
            },
            Command::Compare { left, right } => Plan::Compare {
                left: BoundFile::bind(&home, left)?,
                right: BoundFile::bind(&home, right)?,
            },
            Command::CompareFolders { left, right } => Plan::CompareFolders {
                left: BoundFolder::bind(&home, left)?,
                right: BoundFolder::bind(&home, right)?,
            },
        };
        Ok(Self {
            home: Arc::new(home),
            plan,
        })
    }

    fn current_home(&self, home: &Path) -> Result<File, String> {
        let current = home_fd(home)?;
        if Id::from(&metadata(&current)?) != Id::from(&metadata(&self.home)?) {
            return Err("The configured home folder changed after review".into());
        }
        Ok(current)
    }

    pub(crate) fn run(&self, home: &Path, stop: &Cancellation) -> Result<String, String> {
        stop.check()?;
        let current = self.current_home(home)?;
        let result = match &self.plan {
            Plan::List(folder) => {
                folder.check(&current)?;
                let inventory = folder.inventory(stop)?;
                inventory.check(folder, &self.current_home(home)?, stop)?;
                inventory.list()
            }
            Plan::Hash { file, expected } => {
                file.check(&current)?;
                let digest = checksum(file, stop)?;
                file.check(&self.current_home(home)?)?;
                match expected {
                    Some(expected) if digest == *expected => format!(
                        "SHA-256 matches the reviewed checksum for {}",
                        file.target.label()
                    ),
                    Some(_) => format!(
                        "SHA-256 does not match for {} · calculated {digest}",
                        file.target.label()
                    ),
                    None => format!("SHA-256 for {} · {digest}", file.target.label()),
                }
            }
            Plan::Compare { left, right } => {
                left.check(&current)?;
                right.check(&current)?;
                let equal = compare(left, right, stop)?;
                let current = self.current_home(home)?;
                left.check(&current)?;
                right.check(&current)?;
                let result = if equal {
                    "Byte-for-byte match"
                } else {
                    "Documents differ"
                };
                format!(
                    "{result} · {} and {}",
                    left.target.label(),
                    right.target.label()
                )
            }
            Plan::CompareFolders { left, right } => {
                left.check(&current)?;
                right.check(&current)?;
                let left_inventory = left.inventory(stop)?;
                let right_inventory = right.inventory(stop)?;
                let current = self.current_home(home)?;
                left_inventory.check(left, &current, stop)?;
                right_inventory.check(right, &current, stop)?;
                compare_inventories(
                    &left_inventory,
                    &right_inventory,
                    (&left.target, &right.target),
                )
            }
        };
        stop.check()?;
        Ok(result)
    }
}

fn checksum(file: &BoundFile, stop: &Cancellation) -> Result<String, String> {
    let mut reader = file.reader()?;
    let mut digest = Sha256::new();
    let mut buffer = [0; CHUNK];
    read_chunks(file.stamp.len, stop, |count| {
        reader.read_exact(&mut buffer[..count])?;
        digest.update(&buffer[..count]);
        Ok(true)
    })?;
    require_eof(&mut reader)?;
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn compare(left: &BoundFile, right: &BoundFile, stop: &Cancellation) -> Result<bool, String> {
    if left.stamp.len != right.stamp.len {
        return Ok(false);
    }
    let mut first = left.reader()?;
    let mut second = right.reader()?;
    let mut a = [0; CHUNK];
    let mut b = [0; CHUNK];
    let equal = read_chunks(left.stamp.len, stop, |count| {
        first.read_exact(&mut a[..count])?;
        second.read_exact(&mut b[..count])?;
        Ok(a[..count] == b[..count])
    })?;
    if equal {
        require_eof(&mut first)?;
        require_eof(&mut second)?;
    }
    Ok(equal)
}

fn read_chunks(
    mut remaining: u64,
    stop: &Cancellation,
    mut read: impl FnMut(usize) -> io::Result<bool>,
) -> Result<bool, String> {
    while remaining > 0 {
        stop.check()?;
        let count = remaining.min(CHUNK as u64) as usize;
        if !read(count)
            .map_err(|error| format!("Could not finish reading the reviewed document: {error}"))?
        {
            return Ok(false);
        }
        remaining -= count as u64;
    }
    Ok(true)
}

fn require_eof(file: &mut File) -> Result<(), String> {
    match file.read(&mut [0; 1]) {
        Ok(0) => Ok(()),
        Ok(_) => Err("The reviewed document grew while being read".into()),
        Err(error) => Err(format!(
            "Cannot verify the end of the reviewed document: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fixture() -> (tempfile::TempDir, Folder) {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join("Downloads/Intake")).unwrap();
        (
            home,
            Folder {
                root: Root::Downloads,
                child: Some("Intake".into()),
            },
        )
    }

    fn checksum_for(folder: &Folder, name: &str) -> Command {
        Command::Checksum {
            file: Document {
                folder: folder.clone(),
                name: name.into(),
            },
        }
    }

    #[test]
    fn scope_rejects_symlinks_hardlinks_executables_and_fifos() {
        let (home, folder) = fixture();
        let root = home.path().join(folder.relative());
        let outside = home.path().join("unreviewed.txt");
        fs::write(&outside, b"fixture").unwrap();
        symlink(&outside, root.join("link.txt")).unwrap();
        fs::hard_link(&outside, root.join("hard.txt")).unwrap();
        let executable = root.join("executable.txt");
        fs::write(&executable, b"fixture").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let pipe = CString::new(root.join("pipe.txt").as_os_str().as_bytes()).unwrap();
        // SAFETY: pipe is a NUL-terminated path within this temporary fixture.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        for name in ["link.txt", "hard.txt", "executable.txt", "pipe.txt"] {
            assert!(
                Review::prepare(&checksum_for(&folder, name), home.path()).is_err(),
                "{name}"
            );
        }
        symlink(&root, home.path().join("Documents")).unwrap();
        let list = Command::List {
            folder: Folder {
                root: Root::Documents,
                child: None,
            },
        };
        assert!(Review::prepare(&list, home.path()).is_err());
        let list = Review::prepare(&Command::List { folder }, home.path()).unwrap();
        assert_eq!(
            list.run(home.path(), &Cancellation::default()).unwrap(),
            "No eligible documents in the reviewed folder"
        );
    }

    #[test]
    fn reads_stay_bounded_cancelable_and_refuse_changed_file_permissions() {
        let (home, folder) = fixture();
        let area = home.path().join(folder.relative());
        let document = area.join("large.txt");
        File::create(&document)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(Review::prepare(&checksum_for(&folder, "large.txt"), home.path()).is_err());

        let first = area.join("first.txt");
        let second = area.join("second.txt");
        let mut bytes = vec![b'a'; CHUNK * 2 + 19];
        fs::write(&first, &bytes).unwrap();
        bytes[CHUNK + 12] = b'b';
        fs::write(&second, &bytes).unwrap();
        let compare = Command::Compare {
            left: Document {
                folder: folder.clone(),
                name: "first.txt".into(),
            },
            right: Document {
                folder: folder.clone(),
                name: "second.txt".into(),
            },
        };
        let review = Review::prepare(&compare, home.path()).unwrap();
        assert!(
            review
                .run(home.path(), &Cancellation::default())
                .unwrap()
                .starts_with("Documents differ")
        );
        let stop = Cancellation::default();
        stop.request();
        assert!(review.run(home.path(), &stop).is_err());

        let digest = Review::prepare(&checksum_for(&folder, "first.txt"), home.path()).unwrap();
        let original = fs::metadata(&first).unwrap().permissions().mode();
        fs::set_permissions(&first, fs::Permissions::from_mode(original ^ 0o040)).unwrap();
        assert!(digest.run(home.path(), &Cancellation::default()).is_err());
    }

    #[test]
    fn an_over_budget_inventory_refuses_a_partial_listing() {
        let (home, folder) = fixture();
        let area = home.path().join(folder.relative());
        for i in 0..=MAX_RESULTS {
            File::create(area.join(format!("{i}.txt"))).unwrap();
        }
        let review = Review::prepare(&Command::List { folder }, home.path()).unwrap();
        assert!(
            review
                .run(home.path(), &Cancellation::default())
                .unwrap_err()
                .contains("40 eligible")
        );
    }

    #[test]
    fn metadata_comparison_rechecks_file_changes_and_scan_budget() {
        let (home, folder) = fixture();
        let area = home.path().join(folder.relative());
        let file = area.join("fixture.txt");
        fs::write(&file, b"abc").unwrap();
        let home_handle = home_fd(home.path()).unwrap();
        let bound = BoundFolder::bind(&home_handle, &folder).unwrap();
        let stop = Cancellation::default();
        let inventory = bound.inventory(&stop).unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        fs::set_permissions(&file, fs::Permissions::from_mode(mode ^ 0o040)).unwrap();
        assert!(
            inventory
                .check(&bound, &home_handle, &stop)
                .unwrap_err()
                .contains("document changed")
        );

        for index in 0..MAX_SCAN {
            File::create(area.join(format!("ignored-{index}.dat"))).unwrap();
        }
        assert!(
            bound
                .inventory(&stop)
                .err()
                .unwrap()
                .contains("512 entries")
        );
    }
}

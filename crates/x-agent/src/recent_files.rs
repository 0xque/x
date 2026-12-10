//! Bounded, local recent-file discovery for dependency-aware voice plans.
//! Files are matched only by metadata inside owner-scoped roots. Contents are
//! never read and symlinks/executables are never returned.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Local, NaiveDate};
use serde::Serialize;

const MAX_WALK: usize = 4_000;
const MAX_DEPTH: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Root {
    Downloads,
}

impl Root {
    fn path(self, home: &Path) -> PathBuf {
        match self {
            Self::Downloads => home.join("Downloads"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Downloads",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Period {
    Yesterday,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Query {
    pub root: Root,
    pub extension: String,
    pub period: Period,
}

impl Query {
    pub fn yesterday_pdf() -> Self {
        Self {
            root: Root::Downloads,
            extension: "pdf".into(),
            period: Period::Yesterday,
        }
    }

    pub fn describe(&self) -> String {
        format!(
            "one .{} file in {} modified yesterday",
            self.extension,
            self.root.label()
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FileKey {
    path: PathBuf,
    len: u64,
    modified_ns: u128,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl FileKey {
    fn from_path(path: &Path) -> Result<Self, String> {
        let metadata =
            fs::symlink_metadata(path).map_err(|error| format!("File disappeared: {error}"))?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err("Recent-file results must be ordinary local files".into());
        }
        if executable(path, &metadata) {
            return Err("Executable files are not eligible for recent-file actions".into());
        }
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("File is unavailable: {error}"))?;
        let modified = metadata
            .modified()
            .map_err(|_| "File modification time is unavailable")?;
        let modified_ns = modified
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "File modification time is invalid")?
            .as_nanos();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Ok(Self {
                path: canonical,
                len: metadata.len(),
                modified_ns,
                dev: metadata.dev(),
                ino: metadata.ino(),
            })
        }
        #[cfg(not(unix))]
        {
            Ok(Self {
                path: canonical,
                len: metadata.len(),
                modified_ns,
            })
        }
    }

    pub fn display_name(&self) -> String {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file")
            .to_owned()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self, home: &Path, root: Root) -> Result<PathBuf, String> {
        let allowed = scoped_root(home, root)?;
        if !self.path.starts_with(&allowed) {
            return Err("The reviewed file is outside its approved folder".into());
        }
        let current = Self::from_path(&self.path)?;
        if current != *self {
            return Err("The exact reviewed file changed after discovery".into());
        }
        Ok(current.path)
    }
}

fn executable(path: &Path, metadata: &fs::Metadata) -> bool {
    let blocked = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            [
                "desktop", "sh", "exe", "bat", "cmd", "com", "msi", "ps1", "appimage", "jar", "run",
            ]
            .iter()
            .any(|blocked| value.eq_ignore_ascii_case(blocked))
        });
    if blocked {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn scoped_root(home: &Path, root: Root) -> Result<PathBuf, String> {
    let path = root.path(home);
    let metadata = fs::symlink_metadata(&path)
        .map_err(|_| format!("{} folder is unavailable", root.label()))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(format!("{} must be an ordinary local folder", root.label()));
    }
    path.canonicalize()
        .map_err(|_| format!("{} folder is unavailable", root.label()))
}

fn expected_date(period: Period) -> Result<NaiveDate, String> {
    let today = Local::now().date_naive();
    match period {
        Period::Yesterday => today
            .pred_opt()
            .ok_or_else(|| "Could not determine yesterday".into()),
    }
}

fn modified_date(metadata: &fs::Metadata) -> Option<NaiveDate> {
    let modified = metadata.modified().ok()?;
    Some(DateTime::<Local>::from(modified).date_naive())
}

pub fn find_one(query: &Query, home: &Path) -> Result<FileKey, String> {
    find_one_on(query, home, expected_date(query.period)?)
}

pub(crate) fn find_one_on(
    query: &Query,
    home: &Path,
    expected: NaiveDate,
) -> Result<FileKey, String> {
    let extension = query.extension.trim().to_ascii_lowercase();
    if extension != "pdf" {
        return Err("Recent-file voice discovery currently supports PDF files only".into());
    }
    let root = scoped_root(home, query.root)?;
    let mut queue = VecDeque::from([(root, 0usize)]);
    let mut inspected = 0usize;
    let mut matches = Vec::new();

    while let Some((directory, depth)) = queue.pop_front() {
        let read = fs::read_dir(&directory)
            .map_err(|_| format!("Could not read the {} folder", query.root.label()))?;
        for entry in read.flatten() {
            if inspected >= MAX_WALK {
                return Err("Recent-file search exceeded its bounded scan limit".into());
            }
            inspected += 1;
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if depth < MAX_DEPTH {
                    queue.push_back((entry.path(), depth + 1));
                }
                continue;
            }
            if !file_type.is_file()
                || !entry
                    .path()
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case(&extension))
            {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if modified_date(&metadata) != Some(expected) || executable(&entry.path(), &metadata) {
                continue;
            }
            matches.push(FileKey::from_path(&entry.path())?);
            if matches.len() > 1 {
                break;
            }
        }
        if matches.len() > 1 {
            break;
        }
    }

    match matches.as_slice() {
        [] => Err(format!(
            "No {} matched {}",
            query.root.label(),
            query.describe()
        )),
        [file] => Ok(file.clone()),
        _ => Err(format!(
            "More than one {} matched {}; narrow the request before opening anything",
            query.root.label(),
            query.describe()
        )),
    }
}

pub fn open_exact(key: &FileKey, home: &Path, root: Root) -> Result<String, String> {
    let path = key.current(home, root)?;
    crate::quick::files::launch_path(&path)?;
    Ok(format!(
        "Requested {} with the system file opener",
        key.display_name()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_scoped_pdf_is_bound_and_stale_metadata_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let downloads = home.join("Downloads");
        fs::create_dir(&downloads).unwrap();
        let file = downloads.join("report.pdf");
        fs::write(&file, b"one").unwrap();
        let date = modified_date(&fs::metadata(&file).unwrap()).unwrap();
        let key = find_one_on(&Query::yesterday_pdf(), home, date).unwrap();
        assert_eq!(key.display_name(), "report.pdf");
        assert_eq!(
            key.current(home, Root::Downloads).unwrap(),
            file.canonicalize().unwrap()
        );

        fs::write(&file, b"changed length").unwrap();
        assert!(key.current(home, Root::Downloads).is_err());
    }

    #[test]
    fn ambiguity_symlinks_and_out_of_scope_files_fail_closed() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let downloads = home.join("Downloads");
        fs::create_dir(&downloads).unwrap();
        let first = downloads.join("first.pdf");
        let second = downloads.join("second.pdf");
        fs::write(&first, b"a").unwrap();
        fs::write(&second, b"b").unwrap();
        let date = modified_date(&fs::metadata(&first).unwrap()).unwrap();
        assert!(find_one_on(&Query::yesterday_pdf(), home, date).is_err());

        fs::remove_file(&second).unwrap();
        let key = find_one_on(&Query::yesterday_pdf(), home, date).unwrap();
        let outside = home.join("outside.pdf");
        fs::write(&outside, b"a").unwrap();
        let mut forged = key.clone();
        forged.path = outside.canonicalize().unwrap();
        assert!(forged.current(home, Root::Downloads).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            fs::remove_file(&first).unwrap();
            symlink(&outside, downloads.join("linked.pdf")).unwrap();
            assert!(find_one_on(&Query::yesterday_pdf(), home, date).is_err());
        }
    }

    #[test]
    fn only_pdf_queries_are_supported() {
        let query = Query {
            root: Root::Downloads,
            extension: "zip".into(),
            period: Period::Yesterday,
        };
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Downloads")).unwrap();
        assert!(find_one_on(&query, temp.path(), Local::now().date_naive()).is_err());
    }

    #[test]
    fn system_time_to_local_date_is_stable_for_fixture_metadata() {
        let now = SystemTime::now();
        let date = DateTime::<Local>::from(now).date_naive();
        let temp = tempfile::NamedTempFile::new().unwrap();
        let metadata_date = modified_date(&temp.as_file().metadata().unwrap()).unwrap();
        assert!(
            metadata_date == date
                || metadata_date == date.pred_opt().unwrap()
                || metadata_date == date.succ_opt().unwrap()
        );
    }
}

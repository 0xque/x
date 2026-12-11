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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        blocked || metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        blocked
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
    find_unique(
        query.root,
        home,
        &query.describe(),
        |entry| {
            entry
                .path()
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.eq_ignore_ascii_case(&extension))
        },
        |metadata| modified_date(metadata) == Some(expected),
    )
}

pub(crate) fn validate_download_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 255
        || name.trim() != name
        || name.starts_with('.')
        || name.ends_with('.')
        || name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':' | '"' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Err("Give one exact filename in Downloads, without a directory".into());
    }
    Ok(())
}

pub(crate) fn find_named_download(name: &str, home: &Path) -> Result<FileKey, String> {
    validate_download_name(name)?;
    find_unique(
        Root::Downloads,
        home,
        &format!("filename {name:?}"),
        |entry| entry.file_name() == name,
        |_| true,
    )
}

impl FileKey {
    pub(crate) fn describe_download(&self, home: &Path) -> Result<String, String> {
        let path = self.current(home, Root::Downloads)?;
        let root = scoped_root(home, Root::Downloads)?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| "The file left Downloads")?;
        Ok(format!(
            "Found {:?} in Downloads ({} bytes)",
            relative, self.len
        ))
    }
}

fn find_unique(
    selected_root: Root,
    home: &Path,
    description: &str,
    name_matches: impl Fn(&fs::DirEntry) -> bool,
    metadata_matches: impl Fn(&fs::Metadata) -> bool,
) -> Result<FileKey, String> {
    let root = scoped_root(home, selected_root)?;
    let mut queue = VecDeque::from([(root.clone(), 0usize)]);
    let mut inspected = 0usize;
    let mut result = None;

    while let Some((directory, depth)) = queue.pop_front() {
        if directory.canonicalize().ok().as_ref() != Some(&directory) {
            return Err("A folder changed while searching Downloads".into());
        }
        let read = fs::read_dir(&directory)
            .map_err(|_| format!("Could not read the {} folder", selected_root.label()))?;
        for entry in read {
            if inspected >= MAX_WALK {
                return Err("Downloads search exceeded its bounded scan limit".into());
            }
            inspected += 1;
            let entry = entry.map_err(|_| "Could not inspect a Downloads entry")?;
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let file_type = entry.file_type().map_err(|_| "A Downloads entry changed")?;
            if file_type.is_dir() {
                if depth < MAX_DEPTH {
                    queue.push_back((entry.path(), depth + 1));
                }
                continue;
            }
            if !file_type.is_file() || !name_matches(&entry) {
                continue;
            }
            let metadata = entry
                .metadata()
                .map_err(|_| "A matching Downloads entry changed")?;
            let path = entry.path();
            if !metadata_matches(&metadata) || executable(&path, &metadata) {
                continue;
            }
            let key = FileKey::from_path(&path)?;
            if key.path != path || !key.path.starts_with(&root) {
                return Err("A matching file changed or left Downloads".into());
            }
            if result.is_some() {
                return Err(format!(
                    "More than one {} matched {description}; narrow the request before opening anything",
                    selected_root.label()
                ));
            }
            result = Some(key);
        }
    }

    let key =
        result.ok_or_else(|| format!("No {} matched {description}", selected_root.label()))?;
    key.current(home, selected_root)?;
    Ok(key)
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
    fn named_download_requires_one_exact_ordinary_match_in_scope() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let downloads = home.join("Downloads");
        let receipts = downloads.join("Receipts");
        fs::create_dir_all(&receipts).unwrap();
        let name = "Trip report.txt";
        fs::write(home.join(name), b"out of scope").unwrap();
        fs::write(receipts.join(name), b"metadata only").unwrap();

        let file = find_named_download(name, home).unwrap();
        assert_eq!(file.display_name(), name);
        assert!(file.describe_download(home).unwrap().contains("Receipts"));
        assert!(find_named_download("trip report.txt", home).is_err());
        fs::write(downloads.join(name), b"duplicate").unwrap();
        assert!(
            find_named_download(name, home)
                .unwrap_err()
                .contains("More than one")
        );

        for unsafe_name in [
            "../Trip report.txt",
            "/tmp/report.txt",
            "C:report.txt",
            ".hidden",
            "report.txt\n",
        ] {
            assert!(find_named_download(unsafe_name, home).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn named_download_excludes_links_and_executables() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let downloads = home.join("Downloads");
        fs::create_dir(&downloads).unwrap();
        let target = home.join("outside.txt");
        fs::write(&target, b"outside").unwrap();
        symlink(&target, downloads.join("linked.txt")).unwrap();
        assert!(find_named_download("linked.txt", home).is_err());

        let executable = downloads.join("runnable.txt");
        fs::write(&executable, b"fixture").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(find_named_download("runnable.txt", home).is_err());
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

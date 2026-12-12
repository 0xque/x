//! A small owner-local notebook. A reviewed append binds one exact note revision.

use std::collections::HashSet;
use std::fs::{self, DirBuilder};
use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cancellation::Cancellation;
use crate::owner_file::open_file;

const STATE: &str = "notes.json";
const LOCK: &str = "notes.lock";
const MAX_NOTES: usize = 48;
const MAX_BOOK_BYTES: u64 = 128 * 1024;
const MAX_NOTE_BYTES: usize = 12 * 1024;
const MAX_INPUT: usize = 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Command {
    Create { title: String, markdown: String },
    Append { title: String, markdown: String },
    Rename { title: String, new_title: String },
    Read { title: String },
    List,
}

fn validate_title(title: &str) -> Result<(), String> {
    if title.is_empty()
        || title.chars().count() > 64
        || title.trim() != title
        || !title.chars().any(char::is_alphanumeric)
        || title
            .chars()
            .any(|ch| !(ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_')))
    {
        return Err(
            "Use a note title of up to 64 letters, numbers, spaces, dashes or underscores".into(),
        );
    }
    Ok(())
}

fn valid_markdown(markdown: &str, limit: usize) -> bool {
    !markdown.trim().is_empty()
        && markdown.len() <= limit
        && !markdown.chars().any(|ch| {
            (ch.is_control() && !matches!(ch, '\n' | '\t'))
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Command {
    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Create { title, markdown } | Self::Append { title, markdown } => {
                validate_title(title)?;
                if !valid_markdown(markdown, MAX_INPUT) {
                    return Err("Use 1–1024 bytes of Markdown without control characters".into());
                }
                Ok(())
            }
            Self::Rename { title, new_title } => {
                validate_title(title)?;
                validate_title(new_title)
            }
            Self::Read { title } => validate_title(title),
            Self::List => Ok(()),
        }
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Create { title, .. } => format!("Create local note {title:?}"),
            Self::Append { title, .. } => format!("Append to local note {title:?}"),
            Self::Rename { title, new_title } => {
                format!("Rename local note {title:?} to {new_title:?}")
            }
            Self::Read { title } => format!("Read local note {title:?}"),
            Self::List => "List local notes".into(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Note {
    pub(crate) id: Uuid,
    pub(crate) title: String,
    pub(crate) revision: u32,
    pub(crate) markdown: String,
}

impl Note {
    pub(crate) fn rendered(&self) -> String {
        format!("# {}\n\n{}", self.title, self.markdown)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Book {
    version: u8,
    notes: Vec<Note>,
}

impl Book {
    fn empty() -> Self {
        Self {
            version: 1,
            notes: Vec::new(),
        }
    }

    fn reviewed_note_mut(&mut self, reviewed: &Note) -> Result<&mut Note, String> {
        self.notes
            .iter_mut()
            .find(|note| **note == *reviewed)
            .ok_or_else(|| "The exact reviewed note changed. Open a new review.".into())
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.notes.len() > MAX_NOTES {
            return Err("Unsupported local notebook format or capacity".into());
        }
        let mut ids = HashSet::new();
        let mut titles = HashSet::new();
        for note in &self.notes {
            validate_title(&note.title)?;
            if note.id.is_nil()
                || note.revision == 0
                || !ids.insert(note.id)
                || !titles.insert(note.title.to_lowercase())
                || !valid_markdown(&note.markdown, MAX_NOTE_BYTES)
            {
                return Err("Local notebook contains an invalid or duplicate note".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Store {
    directory: PathBuf,
}

impl Store {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub(crate) fn find(&self, title: &str) -> Result<Note, String> {
        let title_key = title.to_lowercase();
        self.read()?
            .notes
            .into_iter()
            .find(|note| note.title.to_lowercase() == title_key)
            .ok_or_else(|| format!("No local note named {title:?}"))
    }

    pub(crate) fn list(&self) -> Result<String, String> {
        let mut notes = self.read()?.notes;
        notes.sort_by_key(|note| note.title.to_lowercase());
        if notes.is_empty() {
            return Ok("No local notes".into());
        }
        Ok(notes
            .into_iter()
            .map(|note| format!("{} · revision {}", note.title, note.revision))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    pub(crate) fn create(
        &self,
        title: &str,
        markdown: &str,
        stop: &Cancellation,
    ) -> Result<(), String> {
        self.update(stop, |book| {
            let key = title.to_lowercase();
            if book
                .notes
                .iter()
                .any(|note| note.title.to_lowercase() == key)
            {
                return Err(format!("A local note named {title:?} already exists"));
            }
            if book.notes.len() == MAX_NOTES {
                return Err("The local notebook has reached its 48-note limit".into());
            }
            book.notes.push(Note {
                id: Uuid::new_v4(),
                title: title.into(),
                revision: 1,
                markdown: markdown.into(),
            });
            Ok(())
        })
    }

    pub(crate) fn append(
        &self,
        reviewed: &Note,
        markdown: &str,
        stop: &Cancellation,
    ) -> Result<u32, String> {
        self.update(stop, |book| {
            let note = book.reviewed_note_mut(reviewed)?;
            if note.markdown.len() + 2 + markdown.len() > MAX_NOTE_BYTES {
                return Err("The note has reached its 12 KiB limit".into());
            }
            note.revision = note
                .revision
                .checked_add(1)
                .ok_or("Note revision is out of range")?;
            note.markdown.push_str("\n\n");
            note.markdown.push_str(markdown);
            Ok(note.revision)
        })
    }

    pub(crate) fn rename(
        &self,
        reviewed: &Note,
        new_title: &str,
        stop: &Cancellation,
    ) -> Result<u32, String> {
        self.update(stop, |book| {
            let key = new_title.to_lowercase();
            let occupied = book
                .notes
                .iter()
                .any(|note| note.id != reviewed.id && note.title.to_lowercase() == key);
            let note = book.reviewed_note_mut(reviewed)?;
            if occupied {
                return Err(format!("A local note named {new_title:?} already exists"));
            }
            if note.title == new_title {
                return Err("The local note already has the requested title".into());
            }
            note.revision = note
                .revision
                .checked_add(1)
                .ok_or("Note revision is out of range")?;
            note.title = new_title.into();
            Ok(note.revision)
        })
    }

    pub(crate) fn read_reviewed(&self, reviewed: &Note) -> Result<String, String> {
        let current = self.find(&reviewed.title)?;
        if current != *reviewed {
            return Err("The exact reviewed note changed. Open a new review.".into());
        }
        Ok(current.rendered())
    }

    fn check_directory(&self) -> Result<bool, String> {
        let metadata = match fs::symlink_metadata(&self.directory) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(format!("Cannot inspect local notebook: {error}")),
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("Local notebook storage requires an ordinary private directory".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err("Local notebook storage must be owner-only".into());
            }
        }
        Ok(true)
    }

    fn read(&self) -> Result<Book, String> {
        if !self.check_directory()? {
            return Ok(Book::empty());
        }
        let file = match open_file(&self.directory.join(STATE), false) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Book::empty()),
            Err(error) => return Err(format!("Cannot open local notebook: {error}")),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BOOK_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("Cannot read local notebook: {error}"))?;
        if bytes.len() as u64 > MAX_BOOK_BYTES {
            return Err("Local notebook storage exceeds its size limit".into());
        }
        let book: Book =
            serde_json::from_slice(&bytes).map_err(|_| "Local notebook storage is invalid")?;
        book.validate()?;
        Ok(book)
    }

    fn update<T>(
        &self,
        stop: &Cancellation,
        edit: impl FnOnce(&mut Book) -> Result<T, String>,
    ) -> Result<T, String> {
        stop.check()?;
        if !self.check_directory()? {
            let mut builder = DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder
                .create(&self.directory)
                .map_err(|error| format!("Cannot create local notebook: {error}"))?;
            self.check_directory()?;
        }
        let lock = open_file(&self.directory.join(LOCK), true)
            .map_err(|error| format!("Cannot open local notebook lock: {error}"))?;
        lock.try_lock()
            .map_err(|error| format!("Cannot lock local notebook: {error}"))?;
        let result: Result<T, String> = (|| {
            stop.check()?;
            let mut book = self.read()?;
            let outcome = edit(&mut book)?;
            book.validate()?;
            let bytes =
                serde_json::to_vec(&book).map_err(|_| "Cannot encode the local notebook")?;
            if bytes.len() as u64 > MAX_BOOK_BYTES {
                return Err("The local notebook has reached its storage limit".into());
            }
            let mut temporary = tempfile::NamedTempFile::new_in(&self.directory)
                .map_err(|error| format!("Cannot stage the local notebook: {error}"))?;
            temporary
                .write_all(&bytes)
                .and_then(|()| temporary.as_file().sync_all())
                .map_err(|error| format!("Cannot stage the local notebook: {error}"))?;
            stop.check()?;
            temporary
                .persist(self.directory.join(STATE))
                .map_err(|_| "Cannot publish the local notebook")?;
            #[cfg(unix)]
            fs::File::open(&self.directory)
                .and_then(|file| file.sync_all())
                .map_err(|error| format!("Cannot sync the local notebook directory: {error}"))?;
            if self.read()? != book {
                return Err("Could not verify the saved local notebook".into());
            }
            Ok(outcome)
        })();
        let unlocked = lock.unlock();
        let value = result?;
        unlocked.map_err(|error| format!("Cannot unlock local notebook: {error}"))?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_and_capacity_failure_preserve_the_latest_reviewed_revision() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("notes");
        let store = Store::new(path.clone());
        let stop = Cancellation::default();
        stop.request();
        assert!(store.create("Fixture", "First", &stop).is_err());
        assert!(!path.exists());
        let stop = Cancellation::default();
        store.create("Fixture", "First", &stop).unwrap();
        let note = store.find("fixture").unwrap();
        assert!(
            store
                .append(&note, &"x".repeat(MAX_NOTE_BYTES), &stop)
                .is_err()
        );
        assert_eq!(store.find("Fixture").unwrap(), note);
        let lock = open_file(&path.join(LOCK), true).unwrap();
        lock.try_lock().unwrap();
        assert!(store.append(&note, "Ignored", &stop).is_err());
        lock.unlock().unwrap();
        assert_eq!(store.find("Fixture").unwrap(), note);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_notebook_cannot_read_or_replace_its_target() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("synthetic.txt");
        fs::write(&outside, "fixture outside the notebook").unwrap();
        let path = root.path().join("notes");
        let store = Store::new(path.clone());
        let mut builder = DirBuilder::new();
        use std::os::unix::fs::{DirBuilderExt, symlink};
        builder.mode(0o700).create(&path).unwrap();
        symlink(&outside, path.join(STATE)).unwrap();
        assert!(store.list().is_err());
        assert!(
            store
                .create("Fixture", "First", &Cancellation::default())
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(&outside).unwrap(),
            "fixture outside the notebook"
        );
        assert!(
            fs::symlink_metadata(path.join(STATE))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
}

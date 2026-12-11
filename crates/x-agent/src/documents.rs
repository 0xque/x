//! Reviewed read-only document operations confined to explicit local folders.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::cancellation::Cancellation;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::Review;

#[cfg(not(target_os = "linux"))]
#[derive(Clone)]
pub(crate) struct Review;

#[cfg(not(target_os = "linux"))]
impl Review {
    pub(crate) fn prepare(_command: &Command, _home: &Path) -> Result<Self, String> {
        Err("Reviewed document actions require Linux scoped file descriptors".into())
    }

    pub(crate) fn run(&self, _home: &Path, _stop: &Cancellation) -> Result<String, String> {
        Err("Reviewed document actions require Linux scoped file descriptors".into())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    Downloads,
    Documents,
}

impl Root {
    fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Downloads",
            Self::Documents => "Documents",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Folder {
    pub root: Root,
    pub child: Option<String>,
}

impl Folder {
    fn validate(&self) -> Result<(), String> {
        if let Some(child) = &self.child {
            crate::recent_files::validate_download_name(child).map_err(
                |_| "Give one ordinary folder name directly below Downloads or Documents",
            )?;
        }
        Ok(())
    }

    fn relative(&self) -> PathBuf {
        let root = PathBuf::from(self.root.label());
        match &self.child {
            Some(child) => root.join(child),
            None => root,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Document {
    pub folder: Folder,
    pub name: String,
}

impl Document {
    fn validate(&self) -> Result<(), String> {
        self.folder.validate()?;
        validate_name(&self.name)
    }

    fn label(&self) -> String {
        format!("{:?}", self.folder.relative().join(&self.name))
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    crate::recent_files::validate_download_name(name)
        .map_err(|_| "Give one exact document filename without a directory")?;
    let allowed = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["pdf", "txt", "md", "csv"]
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        });
    if !allowed {
        return Err("Supported document types are PDF, TXT, Markdown and CSV".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Command {
    List { folder: Folder },
    Checksum { file: Document },
    Verify { file: Document, expected: String },
    Compare { left: Document, right: Document },
    CompareFolders { left: Folder, right: Folder },
}

impl Command {
    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::List { folder } => folder.validate(),
            Self::Checksum { file } => file.validate(),
            Self::Verify { file, expected } => {
                file.validate()?;
                if expected.len() != 64 || !expected.bytes().all(|ch| ch.is_ascii_hexdigit()) {
                    return Err(
                        "Give the exact 64 hexadecimal characters of the expected SHA-256".into(),
                    );
                }
                Ok(())
            }
            Self::Compare { left, right } => {
                left.validate()?;
                right.validate()?;
                if left == right {
                    return Err("Choose two distinct documents to compare".into());
                }
                Ok(())
            }
            Self::CompareFolders { left, right } => {
                left.validate()?;
                right.validate()?;
                if left == right {
                    return Err("Choose two distinct folders to compare".into());
                }
                Ok(())
            }
        }
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Self::List { folder } => format!("List documents in {:?}", folder.relative()),
            Self::Checksum { file } => format!("Calculate SHA-256 for {}", file.label()),
            Self::Verify { file, expected } => {
                format!("Verify SHA-256 for {} against {expected}", file.label())
            }
            Self::Compare { left, right } => {
                format!(
                    "Compare {} and {} byte for byte",
                    left.label(),
                    right.label()
                )
            }
            Self::CompareFolders { left, right } => format!(
                "Compare document names and sizes in {:?} and {:?}",
                left.relative(),
                right.relative()
            ),
        }
    }
}

#[cfg(all(test, not(target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn unsupported_adapter_refuses_document_review() {
        let command = Command::List {
            folder: Folder {
                root: Root::Documents,
                child: None,
            },
        };
        assert!(
            Review::prepare(&command, Path::new("fixture"))
                .err()
                .unwrap()
                .contains("require Linux")
        );
    }
}

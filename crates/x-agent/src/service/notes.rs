//! Review and execution for the owner-local notebook.

use super::*;
use crate::notes::{Command, Note, Store};

impl Service {
    pub fn configure_note_storage(&mut self, directory: PathBuf) {
        self.notes = Some(Store::new(directory));
    }

    pub(super) fn prepare_note(&self, command: &Command) -> Result<Option<Note>, String> {
        let store = self
            .notes
            .as_ref()
            .ok_or("Local notebook storage is unavailable")?;
        match command {
            Command::Append { title, .. }
            | Command::Rename { title, .. }
            | Command::Read { title } => store.find(title).map(Some),
            Command::Create { .. } | Command::List => Ok(None),
        }
    }

    pub(super) fn execute_note(
        &self,
        command: &Command,
        reviewed: Option<&Note>,
        stop: &Cancellation,
    ) -> Result<tools::ExecutionOutcome, String> {
        use tools::{EffectEvidence, ExecutionOutcome};
        stop.check()?;
        let store = self
            .notes
            .as_ref()
            .ok_or("Local notebook storage is unavailable")?;
        match command {
            Command::Create { title, markdown } => {
                store.create(title, markdown, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Created local note {title:?}"),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Append { markdown, .. } => {
                let reviewed = reviewed.ok_or("The note append has no exact reviewed revision")?;
                let revision = store.append(reviewed, markdown, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!(
                        "Appended to local note {:?} at revision {revision}",
                        reviewed.title
                    ),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Rename { new_title, .. } => {
                let reviewed = reviewed.ok_or("The note rename has no exact reviewed revision")?;
                let revision = store.rename(reviewed, new_title, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Renamed local note to {new_title:?} at revision {revision}"),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Read { .. } | Command::List => {
                let message = match command {
                    Command::Read { .. } => store.read_reviewed(
                        reviewed.ok_or("The note read has no exact reviewed revision")?,
                    )?,
                    _ => store.list()?,
                };
                stop.check()?;
                Ok(ExecutionOutcome::observed(
                    message,
                    EffectEvidence::LocalNoteObservation,
                ))
            }
        }
    }
}

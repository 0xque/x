//! Timer operations at the trusted Actions boundary.

use super::*;
use crate::timers::{self, Command, Store};

impl Service {
    /// The native host supplies its owner-scoped support path, independently of
    /// any active coding project or spoken name.
    pub fn configure_timer_storage(&mut self, directory: PathBuf) {
        self.timers = Some(Store::new(directory));
    }

    pub(super) fn timer_store(&self) -> Result<&Store, String> {
        self.timers
            .as_ref()
            .ok_or_else(|| "Local timer storage is unavailable".into())
    }

    pub(super) fn execute_timer(
        &self,
        command: &Command,
        exact: Option<uuid::Uuid>,
        stop: &Cancellation,
    ) -> Result<tools::ExecutionOutcome, String> {
        use tools::{EffectEvidence, ExecutionOutcome};
        stop.check()?;
        let store = self.timer_store()?;
        match command {
            Command::Start { name, seconds } => {
                store.start(name, *seconds, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Timer {name:?} started"),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::List => {
                let listing = store.list(timers::now_ms()?)?;
                stop.check()?;
                Ok(ExecutionOutcome::observed(
                    listing,
                    EffectEvidence::LocalTimerStateObservation,
                ))
            }
            Command::Cancel { name } => {
                store.cancel(
                    exact.ok_or("The timer cancellation has no reviewed identity")?,
                    stop,
                )?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Timer {name:?} canceled"),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
        }
    }

    /// The native lifecycle watcher is the only consumer. Keep names out of
    /// expiry events and the notification daemon's arguments.
    pub fn poll_timer_expiry(&self) -> Result<usize, String> {
        let Some(store) = &self.timers else {
            return Ok(0);
        };
        let count = store.take_due()?;
        if count > 0 {
            self.emit(
                "info",
                &format!("{count} local timer(s) elapsed. List timers to review."),
            );
        }
        Ok(count)
    }
}

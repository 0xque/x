//! Timer operations at the trusted Actions boundary.

use super::*;
use crate::timers::{self, Command, Receipt, Store};

#[derive(Clone)]
pub(super) enum Review {
    Cancel(uuid::Uuid),
    MarkSeen(Vec<Receipt>),
}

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

    pub(super) fn prepare_timer(&self, command: &Command) -> Result<Option<Review>, String> {
        let store = self.timer_store()?;
        match command {
            Command::Cancel { name } => Ok(Some(Review::Cancel(
                store.running_id(name, timers::now_ms()?)?,
            ))),
            Command::MarkSeen => {
                let receipts = store.inbox(timers::now_ms()?)?;
                if receipts.is_empty() {
                    return Err("No unseen elapsed timers".into());
                }
                Ok(Some(Review::MarkSeen(receipts)))
            }
            _ => Ok(None),
        }
    }

    /// Read the local inbox without occupying the foreground task slot.
    pub fn timer_inbox(&self) -> Result<String, String> {
        let now = timers::now_ms()?;
        let receipts = self.timer_store()?.inbox(now)?;
        Ok(timers::format_inbox(&receipts, now))
    }

    /// Counts are safe for status. Timer names require the explicit inbox read.
    pub fn unseen_timer_count(&self) -> Result<usize, String> {
        Ok(self.timer_store()?.inbox(timers::now_ms()?)?.len())
    }

    pub(super) fn execute_timer(
        &self,
        command: &Command,
        review: Option<&Review>,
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
            Command::Inbox => {
                let message = self.timer_inbox()?;
                stop.check()?;
                Ok(ExecutionOutcome::observed(
                    message,
                    EffectEvidence::LocalTimerStateObservation,
                ))
            }
            Command::MarkSeen => {
                let Some(Review::MarkSeen(receipts)) = review else {
                    return Err("The timer acknowledgement has no reviewed receipts".into());
                };
                store.mark_seen(receipts, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Marked {} elapsed timer notices seen", receipts.len()),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Cancel { name } => {
                let Some(Review::Cancel(id)) = review else {
                    return Err("The timer cancellation has no reviewed identity".into());
                };
                store.cancel(*id, stop)?;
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
                &format!("{count} local timer(s) elapsed. List elapsed timers to review."),
            );
        }
        Ok(count)
    }
}

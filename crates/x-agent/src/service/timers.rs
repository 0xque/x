//! Timer operations at the trusted Actions boundary.

use super::*;
use crate::timers::{self, Command, Receipt, Store};

#[derive(Clone)]
pub(super) enum Review {
    Cancel(uuid::Uuid),
    PendingReminder(Receipt),
    DueReminder(Receipt),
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
        let store = self.store_for(command)?;
        match command {
            Command::Cancel { name } => Ok(Some(Review::Cancel(
                store.running_id(name, timers::now_ms()?)?,
            ))),
            Command::CancelReminder { name } => Ok(Some(Review::PendingReminder(
                store.pending(name, timers::now_ms()?)?,
            ))),
            Command::MarkSeen | Command::MarkRemindersSeen => {
                let receipts = store.inbox(timers::now_ms()?)?;
                if receipts.is_empty() {
                    return Err(if command.is_reminder() {
                        "No unseen due reminders".into()
                    } else {
                        "No unseen elapsed timers".into()
                    });
                }
                Ok(Some(Review::MarkSeen(receipts)))
            }
            Command::Schedule { when, .. } => {
                timers::check_reminder_deadline(
                    timers::reminder_deadline(when)?,
                    timers::now_ms()?,
                )?;
                Ok(None)
            }
            Command::Reschedule { name, when } => {
                let now = timers::now_ms()?;
                timers::check_reminder_deadline(timers::reminder_deadline(when)?, now)?;
                Ok(Some(Review::PendingReminder(store.pending(name, now)?)))
            }
            Command::Snooze { name, until } => {
                let now = timers::now_ms()?;
                timers::check_reminder_deadline(timers::reminder_deadline(until)?, now)?;
                Ok(Some(Review::DueReminder(store.unique_due(name, now)?)))
            }
            _ => Ok(None),
        }
    }

    fn store_for(&self, command: &Command) -> Result<Store, String> {
        let timers = self.timer_store()?;
        Ok(if command.is_reminder() {
            timers.reminders()
        } else {
            timers.clone()
        })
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

    /// Reminders use a distinct inbox and do not occupy the foreground task.
    pub fn reminder_inbox(&self) -> Result<String, String> {
        let receipts = self.timer_store()?.reminders().inbox(timers::now_ms()?)?;
        timers::format_reminder_inbox(&receipts)
    }

    pub fn unseen_reminder_count(&self) -> Result<usize, String> {
        Ok(self
            .timer_store()?
            .reminders()
            .inbox(timers::now_ms()?)?
            .len())
    }

    pub(super) fn execute_timer(
        &self,
        command: &Command,
        review: Option<&Review>,
        stop: &Cancellation,
    ) -> Result<tools::ExecutionOutcome, String> {
        use tools::{EffectEvidence, ExecutionOutcome};
        stop.check()?;
        let store = self.store_for(command)?;
        match command {
            Command::Start { name, seconds } => {
                store.start(name, *seconds, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Timer {name:?} started"),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Schedule { name, when } => {
                store.schedule(name, timers::reminder_deadline(when)?, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Reminder {name:?} scheduled for {when}"),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Reschedule { when, .. } => {
                let Some(Review::PendingReminder(receipt)) = review else {
                    return Err("The reminder reschedule has no reviewed identity".into());
                };
                store.reschedule(receipt, timers::reminder_deadline(when)?, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Reminder {:?} rescheduled to {when}", receipt.name),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::Snooze { until, .. } => {
                let Some(Review::DueReminder(receipt)) = review else {
                    return Err("The reminder snooze has no reviewed receipt".into());
                };
                store.snooze(receipt, timers::reminder_deadline(until)?, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Reminder {:?} snoozed until {until}", receipt.name),
                    EffectEvidence::OwnedFileWrite,
                ))
            }
            Command::List | Command::ListReminders => {
                let now = timers::now_ms()?;
                let listing = if command.is_reminder() {
                    store.list_reminders(now)?
                } else {
                    store.list(now)?
                };
                stop.check()?;
                Ok(ExecutionOutcome::observed(
                    listing,
                    EffectEvidence::LocalTimerStateObservation,
                ))
            }
            Command::Inbox | Command::ReminderInbox => {
                let message = if command.is_reminder() {
                    self.reminder_inbox()?
                } else {
                    self.timer_inbox()?
                };
                stop.check()?;
                Ok(ExecutionOutcome::observed(
                    message,
                    EffectEvidence::LocalTimerStateObservation,
                ))
            }
            Command::MarkSeen | Command::MarkRemindersSeen => {
                let Some(Review::MarkSeen(receipts)) = review else {
                    return Err("The timer acknowledgement has no reviewed receipts".into());
                };
                store.mark_seen(receipts, stop)?;
                let subject = if command.is_reminder() {
                    "due reminders"
                } else {
                    "elapsed timer notices"
                };
                Ok(ExecutionOutcome::confirmed(
                    format!("Marked {} {subject} seen", receipts.len()),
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
            Command::CancelReminder { .. } => {
                let Some(Review::PendingReminder(receipt)) = review else {
                    return Err("The reminder cancellation has no reviewed identity".into());
                };
                store.cancel_reminder(receipt, stop)?;
                Ok(ExecutionOutcome::confirmed(
                    format!("Reminder {:?} canceled", receipt.name),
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

    /// Expiry produces a content-free event inside X, with no desktop popup.
    pub fn poll_reminder_due(&self) -> Result<usize, String> {
        let Some(store) = &self.timers else {
            return Ok(0);
        };
        let count = store.reminders().take_due()?;
        if count > 0 {
            self.emit(
                "info",
                &format!("{count} local reminder(s) due. List due reminders to review."),
            );
        }
        Ok(count)
    }
}

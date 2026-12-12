use super::{InputSource, Origin};
use crate::tools::{Action, Requirement, Risk};
use crate::wm::CloseTarget;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ActionId {
    pub task: u64,
    pub step: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RequestMetadata {
    pub idempotency_key: ActionId,
    pub origin: Origin,
    pub input_source: InputSource,
    pub capability: &'static str,
    pub risk: Risk,
    pub requirements: &'static [Requirement],
}

/// Constructed inside the service from a validated action and trusted task metadata.
#[derive(Clone)]
pub(super) struct ActionRequest {
    pub(super) metadata: RequestMetadata,
    pub(super) action: Action,
    pub(super) close_target: Option<CloseTarget>,
    pub(super) timer_review: Option<super::timers::Review>,
    pub(super) document_review: Option<crate::documents::Review>,
    pub(super) note_review: Option<crate::notes::Note>,
    pub(super) reference_expires: Option<std::time::Instant>,
}

impl ActionRequest {
    pub(super) fn new(
        idempotency_key: ActionId,
        origin: Origin,
        input_source: InputSource,
        action: Action,
        close_target: Option<CloseTarget>,
    ) -> Self {
        let metadata = RequestMetadata {
            idempotency_key,
            origin,
            input_source,
            capability: action.capability().id,
            risk: action.risk(),
            requirements: action.requirements(),
        };
        Self {
            metadata,
            action,
            reference_expires: close_target.as_ref().map(|_| {
                std::time::Instant::now() + crate::context::references::WINDOW_REFERENCE_TTL
            }),
            close_target,
            timer_review: None,
            document_review: None,
            note_review: None,
        }
    }

    pub(super) fn note_literal(&self) -> Option<&str> {
        match &self.action {
            Action::Notes {
                command:
                    crate::notes::Command::Create { markdown, .. }
                    | crate::notes::Command::Append { markdown, .. },
            } => Some(markdown),
            _ => None,
        }
    }

    pub(super) fn review_detail(&self) -> String {
        if let Some(markdown) = self.note_literal() {
            return markdown.into();
        }
        if let Some(super::timers::Review::MarkSeen(receipts)) = &self.timer_review {
            if matches!(
                self.action,
                Action::Timer {
                    command: crate::timers::Command::MarkRemindersSeen
                }
            ) {
                return crate::timers::format_reminder_inbox(receipts)
                    .unwrap_or_else(|error| error);
            }
            let names = receipts
                .iter()
                .map(|receipt| receipt.name.as_str())
                .collect::<Vec<_>>();
            return names.join("\n");
        }
        String::new()
    }

    pub(super) fn title(&self) -> String {
        if let (Some(note), Action::Notes { command }) = (&self.note_review, &self.action) {
            let title = match command {
                crate::notes::Command::Append { .. } => {
                    format!("Append to local note {:?}", note.title)
                }
                crate::notes::Command::Rename { new_title, .. } => {
                    format!("Rename local note {:?} to {new_title:?}", note.title)
                }
                _ => format!("Read local note {:?}", note.title),
            };
            return format!("{title} · revision {}", note.revision);
        }
        if let Some(super::timers::Review::DueReminder(receipt)) = &self.timer_review
            && let Action::Timer {
                command: crate::timers::Command::Snooze { until, .. },
            } = &self.action
            && let Ok(due) = crate::timers::reminder_time(receipt.deadline_ms)
        {
            return format!("Snooze reminder {:?} due {due} until {until}", receipt.name);
        }
        if let Some(super::timers::Review::PendingReminder(receipt)) = &self.timer_review
            && let Ok(when) = crate::timers::reminder_time(receipt.deadline_ms)
        {
            return match &self.action {
                Action::Timer {
                    command: crate::timers::Command::CancelReminder { .. },
                } => format!("Cancel reminder {:?} scheduled for {when}", receipt.name),
                Action::Timer {
                    command: crate::timers::Command::Reschedule { when: next, .. },
                } => format!(
                    "Reschedule reminder {:?} from {when} to {next}",
                    receipt.name
                ),
                _ => self.action.describe(),
            };
        }
        if let Some(super::timers::Review::MarkSeen(receipts)) = &self.timer_review {
            let subject = if matches!(
                self.action,
                Action::Timer {
                    command: crate::timers::Command::MarkRemindersSeen
                }
            ) {
                "due reminders"
            } else {
                "elapsed timer notices"
            };
            return format!("Mark {} {subject} seen", receipts.len());
        }
        if let Some(label) = self.close_target.as_ref().and_then(CloseTarget::label) {
            if matches!(
                self.action,
                Action::Window {
                    op: crate::wm::Op::Close,
                    ..
                }
            ) {
                format!("Close {label}")
            } else {
                format!("{} · exact window: {label}", self.action.describe())
            }
        } else {
            self.action.describe()
        }
    }
}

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
        }
    }

    pub(super) fn review_detail(&self) -> String {
        if let Some(super::timers::Review::MarkSeen(receipts)) = &self.timer_review {
            let names = receipts
                .iter()
                .map(|receipt| receipt.name.as_str())
                .collect::<Vec<_>>();
            return names.join("\n");
        }
        String::new()
    }

    pub(super) fn title(&self) -> String {
        if let Some(super::timers::Review::MarkSeen(receipts)) = &self.timer_review {
            return format!("Mark {} elapsed timer notices seen", receipts.len());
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

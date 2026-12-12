//! Label review and execution states using the current task and typed evidence.

use ::x_agent::phase::Phase;
use ::x_agent::service::Step;
use ::x_agent::tools::EffectState;

pub(super) struct Label {
    pub glyph: &'static str,
    pub text: &'static str,
}

pub(super) fn label(step: &Step, phase: Phase, live_permission: bool) -> Label {
    let (glyph, text) = if let Some(result) = &step.execution {
        match result.checked_state() {
            EffectState::Confirmed => ("✓", "Confirmed"),
            EffectState::Launched => ("→", "Launched; effect unverified"),
            EffectState::Observed => ("→", "Observed; goal unverified"),
            EffectState::Unverified => ("✕", "Effect unverified"),
            EffectState::Failed => ("✕", "Failed"),
        }
    } else {
        match step.status.as_str() {
            "pending" if phase == Phase::AwaitingApproval => ("○", "Approval required"),
            "pending" if phase == Phase::Cancelled => ("○", "Discarded"),
            "pending" if matches!(phase, Phase::Completed | Phase::Failed) => ("○", "Skipped"),
            "pending" => ("○", "Queued"),
            "waiting_input" => ("○", "Waiting for your answer"),
            "waiting_review" => ("○", "Approval required"),
            "waiting_for_permission" if live_permission => ("○", "Renewed approval required"),
            "waiting_for_permission" => ("○", "Approval review unavailable"),
            "running" => ("▸", "Running"),
            "stopping" => ("…", "Stop requested"),
            "cancelled" => ("○", "Stopped"),
            "delivered" => ("→", "Delivery confirmed; code not verified"),
            "launched" => ("→", "Launched; effect unverified"),
            "done" | "tested" => ("○", "Finished"),
            "failed" => ("✕", "Failed"),
            "unverified" => ("✕", "Effect unverified"),
            "skipped" => ("○", "Skipped"),
            _ => ("○", "Status unavailable"),
        }
    };
    Label { glyph, text }
}

pub(super) fn show_pending_detail(step: &Step, phase: Phase) -> bool {
    phase == Phase::AwaitingApproval
        && step.status == "pending"
        && step.request.as_ref().is_some_and(|request| {
            matches!(
                request.capability,
                "timer.mark_seen" | "reminder.mark_seen" | "notes.create" | "notes.append"
            )
        })
}

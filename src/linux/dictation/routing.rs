//! The final-transcript boundary between dictation and Agent commands.
//! Optional text processing may change what gets pasted, never what gets executed.

use crate::agent_host::VoiceMode;

/// Pin the shortcut's meaning before it records. The explicit raw shortcut and
/// recordings made while X is disabled always remain dictation.
pub(super) fn capture_mode(
    raw: bool,
    enabled: bool,
    selected: impl FnOnce() -> VoiceMode,
) -> VoiceMode {
    if raw || !enabled {
        VoiceMode::Dictate
    } else {
        selected()
    }
}

/// Ordinary dictation retains Hex's best-effort release tail. A command-capable
/// capture cannot be submitted after the microphone lost part of that tail.
/// Printed captures feed the dedicated Agent recorder and must fail as well.
pub(super) fn interrupted_command_tail(mode: VoiceMode, raw: bool, printed: bool) -> bool {
    printed || (mode != VoiceMode::Dictate && !raw)
}

/// Called once, with final local transcription only. A consumed command has no
/// dictation output. A policy change cannot reinterpret an accepted recording.
pub(super) fn finalize<T>(
    text: &str,
    captured: VoiceMode,
    current: VoiceMode,
    route: impl FnOnce(VoiceMode, &str) -> bool,
    dictation: impl FnOnce(&str) -> T,
) -> Result<Option<T>, &'static str> {
    if captured != VoiceMode::Dictate {
        if current != captured {
            return Err("Voice mode changed during this recording; repeat the command");
        }
        if route(captured, text) {
            return Ok(None);
        }
    }
    Ok(Some(dictation(text)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Arc;
    use x_agent::hexcli::{Stt, SttError};
    use x_agent::service::{Launcher, Service};

    struct NoExecution;

    impl Stt for NoExecution {
        fn start(&self) -> Result<(), SttError> {
            panic!("no microphone in routing tests")
        }
        fn stop_print(&self) -> Result<String, SttError> {
            panic!("no transcription in routing tests")
        }
        fn cancel(&self) -> Result<(), SttError> {
            panic!("no recording in routing tests")
        }
    }

    impl Launcher for NoExecution {
        fn launch(&self, _: &x_agent::tools::Action) -> Result<String, String> {
            panic!("an unsupported instruction must never execute")
        }
    }

    fn rejecting_service() -> Service {
        Service::new(Arc::new(NoExecution), Arc::new(NoExecution), None)
    }

    #[test]
    fn unsupported_explicit_commands_are_consumed_before_processing_or_paste() {
        for (mode, text) in [
            (VoiceMode::Actions, "frobnicate the quantum wobbler"),
            (VoiceMode::Work, "frobnicate the quantum wobbler"),
            (VoiceMode::Auto, "Friday, frobnicate the quantum wobbler"),
            (
                VoiceMode::Auto,
                "Friday, work frobnicate the quantum wobbler",
            ),
        ] {
            let service = rejecting_service();
            let routed = Cell::new(false);
            let result = finalize(
                text,
                mode,
                mode,
                |mode, original| {
                    crate::agent_host::intercept_with(
                        mode,
                        original,
                        |action_mode, command| {
                            routed.set(true);
                            let error = service.plan_spoken(command, action_mode).expect_err(
                                "the real planner refuses unsupported or unconfigured work",
                            );
                            service.emit("error", &error);
                        },
                        |_| panic!("explicit routes do not ask Smart to classify"),
                    )
                },
                |_| -> String { panic!("an explicit instruction cannot become pasted dictation") },
            );
            assert_eq!(result, Ok(None));
            assert!(routed.get());
            assert!(
                service
                    .snapshot(0)
                    .events
                    .iter()
                    .any(|event| event.kind == "error")
            );
            assert!(service.snapshot(0).task.is_none());
        }
    }

    #[test]
    fn untriggered_auto_and_smart_dictation_keep_their_normal_processing() {
        for mode in [VoiceMode::Auto, VoiceMode::Smart] {
            let service = rejecting_service();
            let result = finalize(
                "a sentence for my notes",
                mode,
                mode,
                |mode, original| {
                    crate::agent_host::intercept_with(
                        mode,
                        original,
                        |_, _| panic!("dictation cannot enter an explicit command route"),
                        |text| {
                            let error = service.plan_smart(text).unwrap_err();
                            assert_eq!(error, x_agent::tools::NOT_A_COMMAND);
                            false
                        },
                    )
                },
                |text| format!("{text}."),
            );
            assert_eq!(result, Ok(Some("a sentence for my notes.".into())));
        }
    }

    #[test]
    fn transformed_dictation_cannot_manufacture_a_command() {
        let routed = Cell::new(0);
        let result = finalize(
            "write my greeting",
            VoiceMode::Auto,
            VoiceMode::Auto,
            |mode, text| {
                routed.set(routed.get() + 1);
                assert_eq!(mode, VoiceMode::Auto);
                assert_eq!(text, "write my greeting");
                false
            },
            |_| "Friday, close the window".to_string(),
        );
        assert_eq!(result, Ok(Some("Friday, close the window".into())));
        assert_eq!(routed.get(), 1, "processed text is never routed again");
    }

    #[test]
    fn every_command_mode_routes_original_text_without_processing_or_output() {
        for mode in [
            VoiceMode::Actions,
            VoiceMode::Work,
            VoiceMode::Auto,
            VoiceMode::Smart,
        ] {
            let result = finalize(
                "Friday, open Firefox",
                mode,
                mode,
                |found, text| {
                    assert_eq!(found, mode);
                    assert_eq!(text, "Friday, open Firefox");
                    true
                },
                |_| -> String { panic!("commands cannot enter dictation processing") },
            );
            assert_eq!(result, Ok(None));
        }
    }

    #[test]
    fn accepted_dictation_stays_dictation_after_mode_switch() {
        let result = finalize(
            "open Firefox",
            VoiceMode::Dictate,
            VoiceMode::Actions,
            |_, _| panic!("late Agent settings cannot claim dictation"),
            |text| format!("{text}."),
        );
        assert_eq!(result, Ok(Some("open Firefox.".into())));
    }

    #[test]
    fn changed_or_disabled_command_mode_discards_without_pasting() {
        for current in [VoiceMode::Dictate, VoiceMode::Work, VoiceMode::Smart] {
            let result = finalize(
                "close this window",
                VoiceMode::Actions,
                current,
                |_, _| panic!("changed policy cannot route old commands"),
                |_| -> String { panic!("cancelled commands cannot become dictation") },
            );
            assert!(result.is_err());
        }
    }

    #[test]
    fn raw_or_disabled_capture_never_initializes_agent_routing() {
        for (raw, enabled) in [(true, true), (true, false), (false, false)] {
            assert_eq!(
                capture_mode(raw, enabled, || panic!("no Agent mode read")),
                VoiceMode::Dictate
            );
        }
        assert_eq!(
            capture_mode(false, true, || VoiceMode::Auto),
            VoiceMode::Auto
        );
    }

    #[test]
    fn interrupted_command_tail_cannot_finish_as_an_action() {
        for mode in [
            VoiceMode::Actions,
            VoiceMode::Work,
            VoiceMode::Auto,
            VoiceMode::Smart,
        ] {
            assert!(interrupted_command_tail(mode, false, false));
            assert!(!interrupted_command_tail(mode, true, false));
            assert!(interrupted_command_tail(mode, false, true));
            assert!(interrupted_command_tail(mode, true, true));
        }
        assert!(!interrupted_command_tail(VoiceMode::Dictate, false, false));
        assert!(interrupted_command_tail(VoiceMode::Dictate, true, true));
    }
}

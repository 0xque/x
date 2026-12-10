//! Local Linux hands-free speech capture. Wake-word mode routes explicit commands.
//! Smart listening previews a small set of local actions without a wake word.
//! Both pause when the dictation shortcut owns the microphone.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use x_agent::service::Mode;

use crate::control::ControlReply;

mod segmenter;
use segmenter::Segment;
#[cfg(target_os = "linux")]
use segmenter::Segmenter;

/// After a bare "Friday", how long the next utterance counts as the command.
const ARMED_FOR: Duration = Duration::from_secs(8);

static STARTED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static WAITING_FOR_QUIET: AtomicBool = AtomicBool::new(false);

fn file() -> Option<PathBuf> {
    crate::app_paths::support_dir()
        .ok()
        .map(|dir| dir.join("x-wake-listen"))
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ListenMode {
    #[default]
    Off,
    Wake,
    Smart,
}

impl ListenMode {
    fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "off" => Some(Self::Off),
            "on" => Some(Self::Wake),
            "smart" => Some(Self::Smart),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Setting {
    mode: ListenMode,
    revision: u64,
}

fn setting() -> MutexGuard<'static, Setting> {
    static SETTING: OnceLock<Mutex<Setting>> = OnceLock::new();
    SETTING
        .get_or_init(|| {
            let mode = file()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|text| ListenMode::parse(&text))
                .unwrap_or_default();
            Mutex::new(Setting { mode, revision: 0 })
        })
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub(super) fn stop() {
    STOP.store(true, Ordering::Release);
}

/// `hex agent listen on|smart|off|status`.
pub(super) fn command(value: &str) -> ControlReply {
    let mut current = setting();
    if value == "status" {
        return ControlReply::done(describe(current.mode));
    }
    let Some(mode) = ListenMode::parse(value) else {
        return ControlReply::error("usage", "listen is on, smart, off or status");
    };
    if mode != ListenMode::Off && !cfg!(target_os = "linux") {
        return ControlReply::error(
            "unsupported",
            "hands-free listening is only available on Linux",
        );
    }
    let Some(path) = file() else {
        return ControlReply::error("failed", "the data folder is unavailable");
    };
    if let Err(error) = super::write_private(&path, value.trim().as_bytes()) {
        return ControlReply::error("failed", format!("couldn't save the setting: {error}"));
    }
    current.mode = mode;
    current.revision = current.revision.wrapping_add(1);
    ControlReply::done(describe(mode))
}

fn describe(mode: ListenMode) -> String {
    describe_state(mode, WAITING_FOR_QUIET.load(Ordering::Acquire))
}

fn describe_state(mode: ListenMode, waiting_for_quiet: bool) -> String {
    let description = match mode {
        ListenMode::Off => "Hands-free listening is off".into(),
        ListenMode::Wake => {
            let words = x_agent::tools::wake_words().join(", ");
            format!(
                "Hands-free listening is on: say {words} and a command. Other speech is dropped"
            )
        }
        ListenMode::Smart => "Smart listening is on. The microphone stays open while listening. \
            Recognized local desktop commands appear in Agent for approval. Other speech is dropped"
            .into(),
    };
    if mode != ListenMode::Off && waiting_for_quiet {
        format!(
            "{description}. Paused after incomplete audio: wait for quiet, or run `hex agent listen on` (wake) or `hex agent listen smart` to rearm in a changed room"
        )
    } else {
        description
    }
}

// ---- what was said ---------------------------------------------------------------------

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Heard {
    /// Not for X.
    Ignore,
    /// Just the wake word; the next utterance is the command.
    Armed,
    Command(Mode, String),
}

#[derive(Default)]
pub(super) struct Wake {
    armed_until: Option<Instant>,
}

impl Wake {
    fn segment(&mut self, segment: Segment) -> Option<Vec<f32>> {
        match segment {
            Segment::Complete(clip) => Some(clip),
            Segment::Discarded => {
                self.armed_until = None;
                None
            }
            Segment::Pending => None,
        }
    }

    pub(super) fn hear(&mut self, text: &str, now: Instant) -> Heard {
        let armed = self.armed_until.take().is_some_and(|until| now < until);
        if let Some(rest) = super::wake_split(text) {
            return match super::split_mode(&rest) {
                Some((mode, command)) => Heard::Command(mode, command),
                None => {
                    self.armed_until = Some(now + ARMED_FOR);
                    Heard::Armed
                }
            };
        }
        if armed && let Some((mode, command)) = super::split_mode(text) {
            return Heard::Command(mode, command);
        }
        Heard::Ignore
    }
}

// ---- the listener ---------------------------------------------------------------------

/// Starts the listener thread once. It waits until either listening mode is enabled.
#[cfg(target_os = "linux")]
pub(crate) fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Err(error) = std::thread::Builder::new()
        .name("x-wake".into())
        .spawn(listen)
    {
        tracing::warn!(%error, "could not start the hands-free listener");
    }
}

/// Hands-free listening is Linux-only for now (see `command`).
#[cfg(not(target_os = "linux"))]
pub(crate) fn start() {}

#[cfg(target_os = "linux")]
fn listen() {
    use crate::audio::{AudioInput, AudioInputEvent};
    use crate::transcription::engine::{TranscriptionEngine, dictation_busy};

    let mut input: Option<AudioInput> = None;
    let mut segmenter = Segmenter::default();
    let mut wake = Wake::default();
    let mut warned = false;
    let mut last_state = "";
    let mut last_setting = None;
    while !STOP.load(Ordering::Acquire) {
        let current = *setting();
        if last_setting != Some(current) {
            input = None;
            segmenter.rearm();
            WAITING_FOR_QUIET.store(false, Ordering::Release);
            wake = Wake::default();
            last_setting = Some(current);
        }
        let (on, labs, busy) = (
            current.mode != ListenMode::Off,
            crate::labs::x_agent(),
            dictation_busy(),
        );
        let engine = TranscriptionEngine::shared();
        let state = match (on, labs, busy, engine.is_some()) {
            (false, ..) => "off",
            (_, false, ..) => "waiting: X is off in Labs",
            (_, _, true, _) => "paused: dictation is active",
            (_, _, _, false) => "waiting: the transcription model is not loaded",
            _ => "listening",
        };
        if state != last_state {
            tracing::info!(state, "hands-free listener");
            last_state = state;
        }
        let idle = state != "listening";
        let Some(engine) = engine.filter(|_| !idle) else {
            // Off, busy dictating, or the model is not ready: the microphone is released.
            input = None;
            segmenter.reset();
            WAITING_FOR_QUIET.store(false, Ordering::Release);
            wake = Wake::default();
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        let open = match input.take() {
            Some(open) => open,
            None => match AudioInput::open_system_default() {
                Ok(open) => open,
                Err(error) => {
                    if !std::mem::replace(&mut warned, true) {
                        tracing::warn!(%error, "hands-free listening could not open the microphone");
                    }
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
            },
        };
        match open.recv_timeout(Duration::from_millis(100)) {
            AudioInputEvent::Chunk { samples, .. } => {
                let rate = open.sample_rate;
                input = Some(open);
                let segment = segmenter.push(&samples, rate);
                WAITING_FOR_QUIET.store(segmenter.waiting_for_quiet(), Ordering::Release);
                if matches!(segment, Segment::Discarded) {
                    super::service().emit(
                        "info",
                        "Hands-free audio was incomplete and discarded. Wait for quiet; if room noise changed, rearm with `hex agent listen on` or `hex agent listen smart`.",
                    );
                }
                if let Some(clip) = wake.segment(segment) {
                    transcribe_and_act(&engine, clip, rate, &mut wake, current);
                }
            }
            AudioInputEvent::Timeout => input = Some(open),
            AudioInputEvent::StreamFailed(error) => {
                segmenter.interrupt();
                wake.segment(Segment::Discarded);
                WAITING_FOR_QUIET.store(true, Ordering::Release);
                tracing::warn!(%error, "hands-free microphone stream failed; partial utterance discarded");
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn transcribe_and_act(
    engine: &std::sync::Arc<crate::transcription::engine::TranscriptionEngine>,
    clip: Vec<f32>,
    rate: u32,
    wake: &mut Wake,
    captured: Setting,
) {
    let clip = crate::dictation::resample_for_parakeet(&clip, rate);
    let ms = clip.len() / 16;
    let vad = crate::transcription::speech_detector::contains_speech(&clip);
    // The voice detector rejected real speech on some microphones. Keep it
    // diagnostic and let the selected command filter decide what to retain.
    tracing::info!(ms, ?vad, "hands-free utterance");
    let Some(selection) = engine.held_selection() else {
        return;
    };
    let text = engine
        .foreground(
            clip,
            Box::new(move |model, samples| {
                let transcriber = crate::transcription::engine::held(model, &selection)
                    .ok_or_else(|| "the transcription model changed".to_string())?;
                crate::transcription::engine::transcribe_clip(transcriber, samples)
                    .map_err(|error| format!("{error:#}"))
            }),
        )
        .map_err(|error| format!("{error:#}"))
        .and_then(|pending| pending.wait())
        .map(|transcribed| transcribed.text);
    let text = match text {
        Ok(text) => text,
        Err(error) => {
            tracing::info!(%error, "hands-free transcription failed");
            return;
        }
    };
    let current = setting();
    if *current != captured
        || STOP.load(Ordering::Acquire)
        || !crate::labs::x_agent()
        || crate::transcription::engine::dictation_busy()
    {
        return;
    }
    if current.mode == ListenMode::Smart {
        // Keep the setting locked through local preview publication so disabling
        // the listener cannot race a new preview after the command returns.
        if super::service().preview_ambient_command(&text).is_err() {
            tracing::debug!("ambient preview declined");
        }
        return;
    }
    drop(current);
    let heard = wake.hear(&text, Instant::now());
    tracing::info!(
        chars = text.chars().count(),
        outcome = match &heard {
            Heard::Ignore => "no wake word",
            Heard::Armed => "wake word, waiting for the command",
            Heard::Command(..) => "wake word and command",
        },
        "hands-free transcribed"
    );
    match heard {
        Heard::Ignore => {}
        Heard::Armed => super::service().emit("info", "Listening: say the command"),
        Heard::Command(mode, command) => {
            super::service().emit("info", &format!("Heard: {command}"));
            if let Err(error) = super::service().plan_hands_free(&command, mode) {
                super::service().emit("error", &error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> Instant {
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BASE.get_or_init(Instant::now) + Duration::from_secs(secs)
    }

    #[test]
    fn smart_listening_is_an_explicit_mode_and_keeps_existing_wake_settings() {
        assert_eq!(ListenMode::default(), ListenMode::Off);
        assert_eq!(ListenMode::parse("on\n"), Some(ListenMode::Wake));
        assert_eq!(ListenMode::parse("smart"), Some(ListenMode::Smart));
        assert_eq!(ListenMode::parse("off"), Some(ListenMode::Off));
        assert_eq!(ListenMode::parse("unknown"), None);
    }

    #[test]
    fn a_wake_word_with_a_command_runs_it_and_anything_else_is_ignored() {
        let mut wake = Wake::default();
        assert_eq!(
            wake.hear("Friday, start coding", at(0)),
            Heard::Command(Mode::Actions, "start coding".into())
        );
        assert_eq!(
            wake.hear("hey friday work add tests", at(1)),
            Heard::Command(Mode::Work, "add tests".into())
        );
        assert_eq!(wake.hear("what time is the meeting", at(2)), Heard::Ignore);
        assert_eq!(wake.hear("I said friday earlier", at(3)), Heard::Ignore);
    }

    #[test]
    fn a_bare_wake_word_takes_the_next_utterance_once_and_only_briefly() {
        let mut wake = Wake::default();
        assert_eq!(wake.hear("Friday", at(0)), Heard::Armed);
        assert_eq!(
            wake.hear("open firefox", at(3)),
            Heard::Command(Mode::Actions, "open firefox".into())
        );
        assert_eq!(wake.hear("open firefox", at(4)), Heard::Ignore, "only once");
        assert_eq!(wake.hear("Friday", at(10)), Heard::Armed);
        assert_eq!(
            wake.hear("open firefox", at(30)),
            Heard::Ignore,
            "the window closed"
        );
    }

    #[test]
    fn incomplete_audio_disarms_a_bare_wake_word() {
        let mut wake = Wake::default();
        assert_eq!(wake.hear("Friday", at(0)), Heard::Armed);
        assert!(wake.segment(Segment::Discarded).is_none());
        assert_eq!(wake.hear("open firefox", at(1)), Heard::Ignore);
        assert_eq!(
            wake.hear("Friday, open firefox", at(2)),
            Heard::Command(Mode::Actions, "open firefox".into())
        );
    }

    #[test]
    fn blocked_listening_status_explains_explicit_rearm() {
        let status = describe_state(ListenMode::Wake, true);
        assert!(status.contains("Paused after incomplete audio"));
        assert!(status.contains("hex agent listen on"));
        assert!(!describe_state(ListenMode::Off, true).contains("Paused"));
        assert!(!describe_state(ListenMode::Wake, false).contains("Paused"));
    }
}

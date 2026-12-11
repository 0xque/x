//! Bounded hands-free capture. Only a quiet endpoint completes an utterance.
//! A limit or stream discontinuity discards speech and drains to a fresh endpoint.

use std::time::Duration;

const SPEECH_OVER_FLOOR_DB: f32 = 10.0;
const MIN_SPEECH_DB: f32 = -55.0;
const FLOOR_PERCENTILE: usize = 20;
const FLOOR_WINDOW: usize = 250;
const HANG: Duration = Duration::from_millis(800);
const MIN_SPEECH: Duration = Duration::from_millis(350);
const MAX_UTTERANCE: Duration = Duration::from_secs(12);
const PRE_ROLL: Duration = Duration::from_millis(300);

#[derive(Debug, PartialEq)]
pub(super) enum Segment {
    Pending,
    Complete(Vec<f32>),
    /// Clear a pending bare wake word as well as the partial audio.
    Discarded,
}

#[derive(Default)]
pub(super) struct Segmenter {
    levels: std::collections::VecDeque<f32>,
    pre: Vec<f32>,
    utterance: Vec<f32>,
    active: bool,
    draining: bool,
    threshold: Option<f32>,
    quiet: usize,
    speech: usize,
}

fn level_db(samples: &[f32]) -> f32 {
    let mean = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    10.0 * mean.max(1e-12).log10()
}

impl Segmenter {
    /// Explicit user rearm abandons both rejected audio and the previous room's
    /// calibration. It is never called automatically on overlength speech.
    pub(super) fn rearm(&mut self) {
        *self = Self::default();
    }

    pub(super) fn waiting_for_quiet(&self) -> bool {
        self.draining
    }

    pub(super) fn reset(&mut self) {
        let levels = std::mem::take(&mut self.levels);
        *self = Self::default();
        self.levels = levels;
    }

    /// Recovery cannot splice the previous stream or its trailing speech into
    /// a new command. Retain the threshold until a complete quiet interval.
    pub(super) fn interrupt(&mut self) {
        let threshold = self.threshold;
        self.reset();
        self.draining = true;
        self.threshold = threshold;
    }

    fn is_speech(&mut self, level: f32) -> bool {
        if self.active || self.draining {
            // Learning voiced samples as room noise would manufacture a quiet
            // endpoint in the middle of a sustained sentence.
            return level >= self.threshold.unwrap_or(MIN_SPEECH_DB);
        }
        self.levels.push_back(level);
        if self.levels.len() > FLOOR_WINDOW {
            self.levels.pop_front();
        }
        let mut sorted: Vec<f32> = self.levels.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let floor = sorted[sorted.len() * FLOOR_PERCENTILE / 100];
        let threshold = (floor + SPEECH_OVER_FLOOR_DB).max(MIN_SPEECH_DB);
        self.threshold = Some(threshold);
        level >= threshold
    }

    fn samples(rate: u32, span: Duration) -> usize {
        (f64::from(rate) * span.as_secs_f64()) as usize
    }

    pub(super) fn push(&mut self, chunk: &[f32], rate: u32) -> Segment {
        if chunk.is_empty() {
            return Segment::Pending;
        }
        if rate == 0 || chunk.iter().any(|sample| !sample.is_finite()) {
            self.interrupt();
            return Segment::Discarded;
        }
        let loud = self.is_speech(level_db(chunk));
        if self.draining {
            self.quiet = if loud {
                0
            } else {
                self.quiet.saturating_add(chunk.len())
            };
            if self.quiet >= Self::samples(rate, HANG) {
                self.reset();
            }
            return Segment::Pending;
        }
        let limit = Self::samples(rate, MAX_UTTERANCE);
        if !self.active {
            if !loud {
                let keep = Self::samples(rate, PRE_ROLL);
                let tail = &chunk[chunk.len().saturating_sub(keep)..];
                self.pre.extend_from_slice(tail);
                if self.pre.len() > keep {
                    self.pre.drain(..self.pre.len() - keep);
                }
                return Segment::Pending;
            }
            self.active = true;
            self.utterance = std::mem::take(&mut self.pre);
        }
        if self.utterance.len().saturating_add(chunk.len()) >= limit {
            self.interrupt();
            return Segment::Discarded;
        }
        self.utterance.extend_from_slice(chunk);
        if loud {
            self.quiet = 0;
            self.speech += chunk.len();
        } else {
            self.quiet += chunk.len();
        }
        if self.quiet < Self::samples(rate, HANG) {
            return Segment::Pending;
        }
        let long_enough = self.speech >= Self::samples(rate, MIN_SPEECH);
        let clip = std::mem::take(&mut self.utterance);
        self.reset();
        if long_enough {
            Segment::Complete(clip)
        } else {
            Segment::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 16_000;

    fn tone(ms: u64, amplitude: f32) -> Vec<f32> {
        (0..RATE as u64 * ms / 1000)
            .map(|i| amplitude * ((i as f32) * 0.3).sin())
            .collect()
    }

    fn feed(seg: &mut Segmenter, audio: &[f32]) -> Vec<Segment> {
        audio
            .chunks(RATE as usize / 50)
            .map(|chunk| seg.push(chunk, RATE))
            .filter(|event| *event != Segment::Pending)
            .collect()
    }

    fn complete_count(events: &[Segment]) -> usize {
        events
            .iter()
            .filter(|event| matches!(event, Segment::Complete(_)))
            .count()
    }

    fn noise(ms: u64, amplitude: f32, seed: u32) -> Vec<f32> {
        let mut x = seed;
        (0..RATE as u64 * ms / 1000)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                amplitude * ((x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn speech_followed_by_silence_completes_with_a_pre_roll() {
        let mut seg = Segmenter::default();
        let mut audio = tone(500, 0.0);
        audio.extend(tone(900, 0.3));
        audio.extend(tone(1200, 0.0));
        let found = feed(&mut seg, &audio);
        let [Segment::Complete(clip)] = found.as_slice() else {
            panic!("one complete utterance")
        };
        let secs = clip.len() as f64 / f64::from(RATE);
        assert!((1.5..2.3).contains(&secs), "{secs}");
    }

    #[test]
    fn active_speech_cannot_become_its_own_noise_floor() {
        let mut seg = Segmenter::default();
        feed(&mut seg, &tone(500, 0.0));
        assert!(feed(&mut seg, &tone(9000, 0.3)).is_empty());
        assert_eq!(complete_count(&feed(&mut seg, &tone(1000, 0.0))), 1);
    }

    #[test]
    fn overlength_speech_is_discarded_and_its_remainder_never_becomes_a_command() {
        let mut seg = Segmenter::default();
        feed(&mut seg, &tone(500, 0.0));
        assert_eq!(feed(&mut seg, &tone(40_000, 0.3)), [Segment::Discarded]);
        assert!(seg.utterance.is_empty() && seg.pre.is_empty());
        assert!(feed(&mut seg, &tone(400, 0.0)).is_empty());
        assert!(
            feed(&mut seg, &tone(900, 0.3)).is_empty(),
            "short pause is still the rejected utterance"
        );
        assert!(feed(&mut seg, &tone(1000, 0.0)).is_empty());
        let mut fresh = tone(900, 0.3);
        fresh.extend(tone(1000, 0.0));
        assert_eq!(complete_count(&feed(&mut seg, &fresh)), 1);
    }

    #[test]
    fn interrupted_stream_discards_partial_and_drains_before_recovery() {
        let mut seg = Segmenter::default();
        feed(&mut seg, &tone(500, 0.0));
        feed(&mut seg, &tone(600, 0.3));
        seg.interrupt();
        let mut rest = tone(900, 0.3);
        rest.extend(tone(1000, 0.0));
        assert!(feed(&mut seg, &rest).is_empty());
        let mut fresh = tone(700, 0.3);
        fresh.extend(tone(1000, 0.0));
        assert_eq!(complete_count(&feed(&mut seg, &fresh)), 1);
    }

    #[test]
    fn a_noisy_microphone_does_not_look_like_endless_speech() {
        let mut seg = Segmenter::default();
        assert!(feed(&mut seg, &noise(15_000, 0.017, 1)).is_empty());
        let mut audio = noise(500, 0.017, 2);
        audio.extend(noise(900, 0.2, 3));
        audio.extend(noise(1500, 0.017, 4));
        assert_eq!(complete_count(&feed(&mut seg, &audio)), 1);
    }

    #[test]
    fn sustained_louder_room_is_discarded_without_completing_speech() {
        let mut seg = Segmenter::default();
        feed(&mut seg, &noise(300, 0.0005, 5));
        assert_eq!(
            feed(&mut seg, &noise(40_000, 0.017, 6)),
            [Segment::Discarded]
        );
        assert!(seg.utterance.is_empty());
        let mut speech_in_new_room = noise(900, 0.2, 7);
        speech_in_new_room.extend(noise(1500, 0.017, 8));
        assert!(feed(&mut seg, &speech_in_new_room).is_empty());
        assert!(seg.waiting_for_quiet());

        // Only the explicit listen on/smart command forgets the old floor.
        seg.rearm();
        assert!(!seg.waiting_for_quiet());
        assert!(feed(&mut seg, &noise(1000, 0.017, 9)).is_empty());
        assert_eq!(complete_count(&feed(&mut seg, &speech_in_new_room)), 1);
    }

    #[test]
    fn clicks_silence_and_invalid_audio_never_complete() {
        let mut seg = Segmenter::default();
        let mut audio = tone(300, 0.0);
        audio.extend(tone(60, 0.5));
        audio.extend(tone(1500, 0.0));
        assert!(feed(&mut seg, &audio).is_empty());
        assert!(feed(&mut seg, &tone(3000, 0.0)).is_empty());
        assert_eq!(seg.push(&[f32::NAN], RATE), Segment::Discarded);
        assert_eq!(seg.push(&[0.0], 0), Segment::Discarded);
    }
}

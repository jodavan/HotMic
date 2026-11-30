use crate::config::DetectionConfig;
use std::time::{Duration, Instant};

/// Detection state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionState {
    /// PTT not pressed, idle
    Idle,
    /// PTT pressed, in grace period (not checking audio yet)
    GracePeriod,
    /// PTT pressed, listening for audio
    Listening,
    /// PTT pressed, audio detected (user is speaking)
    Speaking,
    /// PTT pressed, sustained silence detected (possibly muted)
    MutedDetected,
}

/// Detection engine state machine. Every input carries the time it happened, so the engine
/// never reads the clock itself.
pub struct DetectionEngine {
    state: DetectionState,
    ptt_press_time: Option<Instant>,
    silence_start_time: Option<Instant>,
    last_notification_time: Option<Instant>,

    // Configuration
    grace_period: Duration,
    sustained_silence_threshold: Duration,
    notification_cooldown: Duration,
    silence_db_threshold: f32,
}

impl DetectionEngine {
    pub fn new(config: &DetectionConfig) -> Self {
        let mut engine = Self {
            state: DetectionState::Idle,
            ptt_press_time: None,
            silence_start_time: None,
            last_notification_time: None,
            grace_period: Duration::ZERO,
            sustained_silence_threshold: Duration::ZERO,
            notification_cooldown: Duration::ZERO,
            silence_db_threshold: 0.0,
        };
        engine.apply_config(config);
        engine
    }

    /// Use new timing and threshold values from the next audio reading on.
    pub fn apply_config(&mut self, config: &DetectionConfig) {
        self.grace_period = Duration::from_millis(config.grace_period_ms);
        self.sustained_silence_threshold = Duration::from_millis(config.sustained_silence_ms);
        self.notification_cooldown = Duration::from_millis(config.notification_cooldown_ms);
        self.silence_db_threshold = config.silence_threshold_db;
    }

    /// Get current state
    pub fn state(&self) -> DetectionState {
        self.state
    }

    /// Process PTT key press
    pub fn on_ptt_pressed(&mut self, now: Instant) {
        if self.state == DetectionState::Idle {
            self.state = DetectionState::GracePeriod;
            self.ptt_press_time = Some(now);
            self.silence_start_time = None;
            log::debug!("PTT pressed, entering grace period");
        }
    }

    /// Process PTT key release
    pub fn on_ptt_released(&mut self) {
        self.state = DetectionState::Idle;
        self.ptt_press_time = None;
        self.silence_start_time = None;
        log::debug!("PTT released, returning to idle");
    }

    fn in_cooldown(&self, now: Instant) -> bool {
        self.last_notification_time
            .is_some_and(|last| now.duration_since(last) < self.notification_cooldown)
    }

    /// True once silence has lasted the sustained-silence time.
    fn silence_sustained(&mut self, now: Instant) -> bool {
        let start = *self.silence_start_time.get_or_insert(now);
        now.duration_since(start) >= self.sustained_silence_threshold
    }

    /// Process an audio reading taken at `now`.
    /// Returns true if a notification should be shown
    pub fn on_audio_level(&mut self, level_db: f32, now: Instant) -> bool {
        let loud = level_db > self.silence_db_threshold;

        match self.state {
            DetectionState::Idle => false,
            DetectionState::GracePeriod => {
                if let Some(press_time) = self.ptt_press_time {
                    if now.duration_since(press_time) >= self.grace_period {
                        self.state = DetectionState::Listening;
                        log::debug!("Grace period elapsed, now listening");
                    }
                }
                false
            }
            DetectionState::Listening => {
                if loud {
                    self.state = DetectionState::Speaking;
                    self.silence_start_time = None;
                    log::debug!("Audio detected ({:.1} dB), user is speaking", level_db);
                    return false;
                }
                if !self.silence_sustained(now) {
                    return false;
                }
                self.state = DetectionState::MutedDetected;
                if self.in_cooldown(now) {
                    // Still muted, but an alert went out recently.
                    return false;
                }
                self.last_notification_time = Some(now);
                log::info!("Sustained silence detected - mic may be muted!");
                true
            }
            DetectionState::Speaking => {
                if loud {
                    self.silence_start_time = None;
                } else if self.silence_sustained(now) {
                    // Long silence while PTT held - back to listening
                    self.state = DetectionState::Listening;
                    self.silence_start_time = Some(now);
                }
                false
            }
            DetectionState::MutedDetected => {
                if loud {
                    // Unmuted: show it at once, whatever the cooldown.
                    self.state = DetectionState::Speaking;
                    self.silence_start_time = None;
                } else if !self.in_cooldown(now) {
                    // Still silent after the cooldown: listen again, so a later alert can fire.
                    self.state = DetectionState::Listening;
                    self.silence_start_time = Some(now);
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENT: f32 = -60.0;
    const LOUD: f32 = -30.0;

    fn config(grace: u64, silence: u64, cooldown: u64, threshold: f32) -> DetectionConfig {
        DetectionConfig {
            silence_threshold_db: threshold,
            grace_period_ms: grace,
            sustained_silence_ms: silence,
            notification_cooldown_ms: cooldown,
        }
    }

    /// Default timings: grace 300 ms, sustained silence 500 ms, cooldown 5 s, threshold -50 dB.
    fn engine() -> (DetectionEngine, Instant) {
        (DetectionEngine::new(&config(300, 500, 5000, -50.0)), Instant::now())
    }

    fn ms(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// Feed `level` every 25 ms from `from` to `to` inclusive; returns the times an alert fired.
    fn feed(engine: &mut DetectionEngine, t0: Instant, from: u64, to: u64, level: f32) -> Vec<u64> {
        (from..=to)
            .step_by(25)
            .filter(|&t| engine.on_audio_level(level, ms(t0, t)))
            .collect()
    }

    #[test]
    fn grace_period_ignores_silence() {
        let (mut e, t0) = engine();
        e.on_ptt_pressed(t0);
        assert_eq!(e.state(), DetectionState::GracePeriod);

        assert!(!e.on_audio_level(SILENT, ms(t0, 299)));
        assert_eq!(e.state(), DetectionState::GracePeriod);
        assert!(!e.on_audio_level(SILENT, ms(t0, 300)));
        assert_eq!(e.state(), DetectionState::Listening);
    }

    #[test]
    fn sustained_silence_alerts_once() {
        let (mut e, t0) = engine();
        e.on_ptt_pressed(t0);

        // Listening from 300 ms; silence starts at 325 ms and lasts 500 ms.
        assert_eq!(feed(&mut e, t0, 300, 2000, SILENT), vec![825]);
        assert_eq!(e.state(), DetectionState::MutedDetected);
    }

    #[test]
    fn speech_prevents_the_alert() {
        let (mut e, t0) = engine();
        e.on_ptt_pressed(t0);
        e.on_audio_level(SILENT, ms(t0, 300));

        assert!(!e.on_audio_level(LOUD, ms(t0, 325)));
        assert_eq!(e.state(), DetectionState::Speaking);
        // A pause shorter than the sustained-silence time stays Speaking.
        assert!(feed(&mut e, t0, 350, 800, SILENT).is_empty());
        assert_eq!(e.state(), DetectionState::Speaking);
    }

    #[test]
    fn unmuting_during_cooldown_shows_speaking_at_once() {
        let (mut e, t0) = engine();
        e.on_ptt_pressed(t0);
        assert_eq!(feed(&mut e, t0, 300, 825, SILENT), vec![825]);

        assert!(!e.on_audio_level(LOUD, ms(t0, 900)));
        assert_eq!(e.state(), DetectionState::Speaking);
    }

    #[test]
    fn no_second_alert_inside_the_cooldown() {
        let (mut e, t0) = engine();
        e.on_ptt_pressed(t0);
        assert_eq!(feed(&mut e, t0, 300, 825, SILENT), vec![825]);
        e.on_ptt_released();

        // Second press 1 s later, still muted: no alert until the cooldown (until 5825 ms) ends.
        e.on_ptt_pressed(ms(t0, 1000));
        assert!(feed(&mut e, t0, 1300, 5800, SILENT).is_empty());
        assert_eq!(e.state(), DetectionState::MutedDetected, "the tray still shows the mute");

        // After the cooldown it listens again and alerts after another sustained silence.
        assert_eq!(feed(&mut e, t0, 5825, 7000, SILENT), vec![6325]);
    }

    #[test]
    fn applied_threshold_changes_what_counts_as_speech() {
        let (mut e, t0) = engine();
        e.apply_config(&config(0, 1000, 1000, -20.0));

        e.on_ptt_pressed(t0);
        e.on_audio_level(SILENT, t0); // grace period of 0 ms elapses
        e.on_audio_level(LOUD, ms(t0, 25));

        assert_eq!(e.state(), DetectionState::Listening, "-30 dB is silence under a -20 dB threshold");
    }

    #[test]
    fn release_returns_to_idle() {
        let (mut e, t0) = engine();
        e.on_ptt_pressed(t0);
        e.on_audio_level(SILENT, ms(t0, 300));
        e.on_ptt_released();
        assert_eq!(e.state(), DetectionState::Idle);
        assert!(!e.on_audio_level(SILENT, ms(t0, 2000)));
    }
}

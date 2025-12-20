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
    /// Notification sent, in cooldown
    Cooldown,
}

/// Events that can trigger state transitions
#[derive(Debug, Clone, Copy)]
pub enum DetectionEvent {
    PttPressed,
    PttReleased,
    AudioDetected,
    SilenceDetected,
    GracePeriodElapsed,
    SilenceThresholdReached,
    CooldownElapsed,
}

/// Detection engine state machine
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
    pub fn new(
        grace_period_ms: u64,
        sustained_silence_ms: u64,
        notification_cooldown_ms: u64,
        silence_db_threshold: f32,
    ) -> Self {
        Self {
            state: DetectionState::Idle,
            ptt_press_time: None,
            silence_start_time: None,
            last_notification_time: None,
            grace_period: Duration::from_millis(grace_period_ms),
            sustained_silence_threshold: Duration::from_millis(sustained_silence_ms),
            notification_cooldown: Duration::from_millis(notification_cooldown_ms),
            silence_db_threshold,
        }
    }

    /// Update configuration
    pub fn update_config(
        &mut self,
        grace_period_ms: u64,
        sustained_silence_ms: u64,
        notification_cooldown_ms: u64,
        silence_db_threshold: f32,
    ) {
        self.grace_period = Duration::from_millis(grace_period_ms);
        self.sustained_silence_threshold = Duration::from_millis(sustained_silence_ms);
        self.notification_cooldown = Duration::from_millis(notification_cooldown_ms);
        self.silence_db_threshold = silence_db_threshold;
    }

    /// Get current state
    pub fn state(&self) -> DetectionState {
        self.state
    }

    /// Process PTT key press
    pub fn on_ptt_pressed(&mut self) {
        if self.state == DetectionState::Idle || self.state == DetectionState::Cooldown {
            self.state = DetectionState::GracePeriod;
            self.ptt_press_time = Some(Instant::now());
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

    /// Process audio level reading
    /// Returns true if a notification should be shown
    pub fn on_audio_level(&mut self, level_db: f32) -> bool {
        let now = Instant::now();

        // Check cooldown first
        if let Some(last_notif) = self.last_notification_time {
            if now.duration_since(last_notif) < self.notification_cooldown {
                if self.state == DetectionState::MutedDetected {
                    self.state = DetectionState::Cooldown;
                }
                return false;
            }
        }

        match self.state {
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
                if level_db > self.silence_db_threshold {
                    // Audio detected
                    self.state = DetectionState::Speaking;
                    self.silence_start_time = None;
                    log::debug!("Audio detected ({:.1} dB), user is speaking", level_db);
                    false
                } else {
                    // Silence detected
                    if self.silence_start_time.is_none() {
                        self.silence_start_time = Some(now);
                    }

                    if let Some(silence_start) = self.silence_start_time {
                        if now.duration_since(silence_start) >= self.sustained_silence_threshold {
                            self.state = DetectionState::MutedDetected;
                            self.last_notification_time = Some(now);
                            log::info!("Sustained silence detected - mic may be muted!");
                            return true;
                        }
                    }
                    false
                }
            }
            DetectionState::Speaking => {
                if level_db <= self.silence_db_threshold {
                    // Went silent while speaking - could be a pause
                    if self.silence_start_time.is_none() {
                        self.silence_start_time = Some(now);
                    }

                    if let Some(silence_start) = self.silence_start_time {
                        if now.duration_since(silence_start) >= self.sustained_silence_threshold {
                            // Long silence while PTT held - back to listening
                            self.state = DetectionState::Listening;
                            self.silence_start_time = Some(now);
                        }
                    }
                } else {
                    // Still speaking
                    self.silence_start_time = None;
                }
                false
            }
            DetectionState::MutedDetected | DetectionState::Cooldown => {
                // Check if cooldown has elapsed
                if let Some(last_notif) = self.last_notification_time {
                    if now.duration_since(last_notif) >= self.notification_cooldown {
                        // If still silent and PTT pressed, go back to listening
                        if level_db <= self.silence_db_threshold {
                            self.state = DetectionState::Listening;
                            self.silence_start_time = Some(now);
                        } else {
                            self.state = DetectionState::Speaking;
                            self.silence_start_time = None;
                        }
                    }
                }
                false
            }
            DetectionState::Idle => false,
        }
    }

    /// Check if PTT is active (not idle or cooldown without PTT)
    pub fn is_ptt_active(&self) -> bool {
        !matches!(self.state, DetectionState::Idle)
    }

    /// Reset state machine
    pub fn reset(&mut self) {
        self.state = DetectionState::Idle;
        self.ptt_press_time = None;
        self.silence_start_time = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;

    #[test]
    fn test_basic_flow() {
        let mut engine = DetectionEngine::new(50, 100, 1000, -50.0);

        assert_eq!(engine.state(), DetectionState::Idle);

        engine.on_ptt_pressed();
        assert_eq!(engine.state(), DetectionState::GracePeriod);

        // Wait for grace period
        sleep(Duration::from_millis(60));
        engine.on_audio_level(-60.0); // Silent
        assert_eq!(engine.state(), DetectionState::Listening);

        engine.on_ptt_released();
        assert_eq!(engine.state(), DetectionState::Idle);
    }

    #[test]
    fn test_speaking_detection() {
        let mut engine = DetectionEngine::new(10, 100, 1000, -50.0);

        engine.on_ptt_pressed();
        sleep(Duration::from_millis(15));
        engine.on_audio_level(-60.0); // Grace period elapsed

        // Speak
        engine.on_audio_level(-30.0);
        assert_eq!(engine.state(), DetectionState::Speaking);
    }
}

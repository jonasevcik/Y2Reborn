//! The experimental 24-bit wired playback: when a song uses it, and the Wi-Fi hold that goes
//! with it (the bus load of that stream hangs the player while Wi-Fi runs, so Wi-Fi stays off
//! from before the stream opens until playback ends or moves back to the standard sink).
use crate::*;

/// Whether the Wi-Fi hold still has a 24-bit stream to protect: the song is on the 24-bit sink,
/// on the headphone jack, and it plays or is paused with that sink held.
fn keeps_hold(hires_sink: bool, playback: PlaybackState, held: bool, wired: bool) -> bool {
    hires_sink
        && wired
        && match playback {
            PlaybackState::Playing | PlaybackState::Buffering => true,
            PlaybackState::Paused => held,
            PlaybackState::Stopped | PlaybackState::Error => false,
        }
}

impl Runtime {
    /// The 24-bit output may serve a song now: the listener turned it on, the platform offers it
    /// and the sound goes to the headphone jack (the speaker gains nothing from it).
    pub(crate) fn hires_allowed(&self, speaker: bool) -> bool {
        self.model.settings.hires_output
            && self.model.platform.hires_available
            && !speaker
            && matches!(self.model.output, AudioOutput::Wired)
            && !reborn_audio::hires_broken()
    }

    /// How many bits the file at `path` holds per sample; 0 when it cannot say.
    pub(crate) fn source_bits(path: &std::path::Path) -> u32 {
        reborn_media::Cancel::new()
            .and_then(|cancel| reborn_media::MediaFile::open(path, cancel))
            .map_or(0, |media| media.metadata.source_bits)
    }

    /// Switch Wi-Fi off, and keep it off, before a 24-bit stream opens. False: the radio daemon
    /// did not do it, and the song plays on the standard sink instead.
    pub(crate) fn hires_hold(&mut self) -> bool {
        match wifi::hold_off(self.wifi_idle_off) {
            Ok(()) => {
                // The hold owns the restore now.
                self.wifi_idle_off = false;
                true
            }
            Err(error) => {
                self.log.emit(
                    Level::Warn,
                    "wifi",
                    "hires_hold_failed",
                    &error,
                    None,
                    json!({}),
                );
                false
            }
        }
    }

    /// End the hold: Wi-Fi returns if it was on before or its owner has it switched on.
    pub(crate) fn hires_release(&mut self) {
        if !wifi::held() {
            return;
        }
        match wifi::release_hold() {
            Ok(()) => self.log.emit(
                Level::Info,
                "wifi",
                "hires_hold_released",
                "Wi-Fi may run again",
                None,
                json!({}),
            ),
            Err(error) => self.log.emit(
                Level::Warn,
                "wifi",
                "hires_release_failed",
                &error,
                None,
                json!({}),
            ),
        }
    }

    /// The hold ends once no 24-bit stream is left to protect (`keeps_hold`). Whatever sink is
    /// still open then is closed first: Wi-Fi must not run while the 24-bit one is.
    pub(crate) fn hires_tick(&mut self) {
        let wired = matches!(self.model.output, AudioOutput::Wired);
        let held = self.playback.is_held();
        if !wifi::held()
            || self.pending_reconfiguration.is_some()
            || keeps_hold(self.hires_sink, self.model.playback, held, wired)
        {
            return;
        }
        self.held_since = None;
        self.model.invalidate();
        // A sink that does not close in time keeps the hold; the next tick tries again.
        if self.playback.stop_and_wait(self.model.generation).is_ok() {
            self.hires_sink = false;
            self.hires_release();
        }
    }

    /// `Effect::SetHiresOutput`.
    pub(crate) fn on_set_hires_output(&mut self, on: bool) -> Result<(), String> {
        let on = on && self.model.platform.hires_available;
        if self.model.settings.hires_output == on {
            return Ok(());
        }
        self.model.settings.hires_output = on;
        self.checkpoint();
        if matches!(
            self.model.playback,
            PlaybackState::Playing | PlaybackState::Buffering
        ) {
            // The song plays on the sink the new setting calls for.
            self.load()?;
        } else if !on {
            // A paused 24-bit stream closes before Wi-Fi comes back.
            self.release_hold_with(true);
            self.hires_tick();
        }
        self.dirty.mark_both();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hold_stays_only_while_a_24_bit_stream_exists() {
        use PlaybackState::{Buffering, Error, Paused, Playing, Stopped};
        for state in [Playing, Buffering] {
            assert!(keeps_hold(true, state, false, true), "{state:?}");
        }
        assert!(keeps_hold(true, Paused, true, true));
        // A released pause, a pause before the song started, a stop and a failure.
        assert!(!keeps_hold(true, Paused, false, true));
        assert!(!keeps_hold(true, Stopped, false, true));
        assert!(!keeps_hold(true, Error, false, true));
        // Switched to Bluetooth, or the song is on the 16-bit sink.
        assert!(!keeps_hold(true, Paused, true, false));
        assert!(!keeps_hold(false, Playing, false, true));
    }
}

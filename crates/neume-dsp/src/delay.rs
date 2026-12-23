//! Stereo delay with optional ping-pong cross-feed and a one-pole
//! low-pass / high-pass pair inside the feedback loop.
//!
//! Design matches the well-trodden "Tape Echo / Ping Pong" pattern:
//!
//! ```text
//!  L_in -> mix -> [ delay_L ] -> filter -> feedback_L -+----> wet_L
//!                     ▲                       │       │
//!                     │                       └─ cross┘  (when pingpong)
//!                     │
//!                  feedback signal (post-filter, sign-clamped)
//! ```
//!
//! When `pingpong = false`, feedback returns to the same channel.
//! When `pingpong = true`, feedback crosses sides: L's feedback
//! feeds R's delay input and vice versa. The filter inside the loop
//! prevents the feedback from accumulating DC or shrieking on long
//! decay times.
//!
//! Delay length is interpolated via 4-point Hermite so non-integer
//! delay times (tempo-synced odd subdivisions, smooth pitch-bend
//! sweeps) sound clean.

use serde::{Deserialize, Serialize};

/// Maximum delay time in seconds. The internal ring buffers are
/// sized for this; longer delays would need a larger buffer.
pub const MAX_DELAY_SECONDS: f32 = 4.0;

/// Delay parameters.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DelayParams {
    /// Left-channel delay time in seconds.
    pub time_l_s: f32,
    /// Right-channel delay time in seconds.
    pub time_r_s: f32,
    /// Feedback amount, 0..=1. Above ~0.97 the loop self-oscillates.
    pub feedback: f32,
    /// Cross-feed (ping-pong) amount, 0..=1.
    pub cross_feed: f32,
    /// Low-pass cutoff in the feedback loop (Hz).
    pub lp_hz: f32,
    /// High-pass cutoff in the feedback loop (Hz).
    pub hp_hz: f32,
    /// Dry/wet mix, 0..=1.
    pub mix: f32,
}

impl Default for DelayParams {
    fn default() -> Self {
        Self {
            time_l_s: 0.375, // dotted eighth at 120 BPM.
            time_r_s: 0.500, // quarter at 120 BPM.
            feedback: 0.45,
            cross_feed: 0.5,
            lp_hz: 6_000.0,
            hp_hz: 120.0,
            mix: 0.3,
        }
    }
}

/// Live delay instance.
pub struct Delay {
    sample_rate: f32,
    params: DelayParams,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    mask: usize,
    lp_state_l: f32,
    lp_state_r: f32,
    hp_state_l: f32,
    hp_state_r: f32,
    lp_coef: f32,
    hp_coef: f32,
}

impl Delay {
    /// Construct a delay tuned for `sample_rate`.
    pub fn new(sample_rate: f32) -> Self {
        let fs = sample_rate.max(1.0);
        let cap = ((MAX_DELAY_SECONDS * fs) as usize)
            .next_power_of_two()
            .max(2);
        let mut d = Self {
            sample_rate: fs,
            params: DelayParams::default(),
            buf_l: vec![0.0; cap],
            buf_r: vec![0.0; cap],
            write: 0,
            mask: cap - 1,
            lp_state_l: 0.0,
            lp_state_r: 0.0,
            hp_state_l: 0.0,
            hp_state_r: 0.0,
            lp_coef: 0.0,
            hp_coef: 0.0,
        };
        d.recompute();
        d
    }

    /// Read-only parameter snapshot.
    #[must_use]
    pub fn params(&self) -> &DelayParams {
        &self.params
    }

    /// Update parameters; coefficients recompute synchronously.
    /// Delay-time changes are smoothed by the interpolating tap so
    /// short sweeps don't click.
    pub fn set_params(&mut self, params: DelayParams) {
        self.params = params;
        self.recompute();
    }

    /// Process one stereo frame in place.
    pub fn process_frame(&mut self, left: &mut f32, right: &mut f32) {
        let dry_l = *left;
        let dry_r = *right;
        let tap_l = self.read(true, self.params.time_l_s * self.sample_rate);
        let tap_r = self.read(false, self.params.time_r_s * self.sample_rate);
        // Filter the feedback in-loop. Single-pole LP then HP. The
        // recursive filter states are flushed to zero once they decay
        // into the denormal range so a silent-input tail does not
        // stall the FPU on denormals as the echo dies away.
        let lp_l =
            crate::flush_denormal((1.0 - self.lp_coef) * tap_l + self.lp_coef * self.lp_state_l);
        let lp_r =
            crate::flush_denormal((1.0 - self.lp_coef) * tap_r + self.lp_coef * self.lp_state_r);
        self.lp_state_l = lp_l;
        self.lp_state_r = lp_r;
        let hp_l = lp_l - self.hp_state_l;
        let hp_r = lp_r - self.hp_state_r;
        self.hp_state_l =
            crate::flush_denormal(self.hp_coef * self.hp_state_l + (1.0 - self.hp_coef) * lp_l);
        self.hp_state_r =
            crate::flush_denormal(self.hp_coef * self.hp_state_r + (1.0 - self.hp_coef) * lp_r);
        let fb = self.params.feedback.clamp(0.0, 0.97);
        let cross = self.params.cross_feed.clamp(0.0, 1.0);
        let to_l = dry_l + fb * ((1.0 - cross) * hp_l + cross * hp_r);
        let to_r = dry_r + fb * ((1.0 - cross) * hp_r + cross * hp_l);
        self.buf_l[self.write & self.mask] = to_l;
        self.buf_r[self.write & self.mask] = to_r;
        self.write = self.write.wrapping_add(1);
        let mix = self.params.mix.clamp(0.0, 1.0);
        *left = (1.0 - mix) * dry_l + mix * tap_l;
        *right = (1.0 - mix) * dry_r + mix * tap_r;
    }

    /// Process an interleaved stereo buffer in place.
    pub fn process_buffer(&mut self, interleaved: &mut [f32]) {
        debug_assert_eq!(interleaved.len() % 2, 0);
        let mut i = 0;
        while i + 1 < interleaved.len() {
            let (mut l, mut r) = (interleaved[i], interleaved[i + 1]);
            self.process_frame(&mut l, &mut r);
            interleaved[i] = l;
            interleaved[i + 1] = r;
            i += 2;
        }
    }

    fn read(&self, left: bool, delay_samples: f32) -> f32 {
        let buf = if left { &self.buf_l } else { &self.buf_r };
        let delay = delay_samples.clamp(1.0, MAX_DELAY_SECONDS * self.sample_rate - 4.0);
        // Long-running worklets pass 2^24 frames within minutes. Wrap before
        // converting so adjacent samples keep distinct floating-point indices.
        let read_f = (self.write & self.mask) as f32 - delay;
        let read_i = read_f.floor() as isize;
        let frac = read_f - read_i as f32;
        let mask = self.mask as isize;
        let idx = |o: isize| -> usize { ((read_i + o) & mask) as usize };
        let y_prev = buf[idx(-1)];
        let y0 = buf[idx(0)];
        let y1 = buf[idx(1)];
        let y2 = buf[idx(2)];
        hermite4(y_prev, y0, y1, y2, frac)
    }

    fn recompute(&mut self) {
        let lowpass_cutoff = self.params.lp_hz.clamp(20.0, self.sample_rate * 0.49);
        let highpass_cutoff = self.params.hp_hz.clamp(1.0, self.sample_rate * 0.49);
        self.lp_coef = (-2.0 * std::f32::consts::PI * lowpass_cutoff / self.sample_rate).exp();
        self.hp_coef = (-2.0 * std::f32::consts::PI * highpass_cutoff / self.sample_rate).exp();
    }
}

#[inline]
fn hermite4(y_prev: f32, y0: f32, y1: f32, y2: f32, frac: f32) -> f32 {
    let c0 = y0;
    let c1 = 0.5 * (y1 - y_prev);
    let c2 = y_prev - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
    let c3 = 0.5 * (y2 - y_prev) + 1.5 * (y0 - y1);
    ((c3 * frac + c2) * frac + c1) * frac + c0
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn dry_passthrough_at_mix_zero() {
        let mut d = Delay::new(48_000.0);
        d.set_params(DelayParams {
            mix: 0.0,
            feedback: 0.0,
            ..DelayParams::default()
        });
        let mut l = 0.4_f32;
        let mut r = -0.7_f32;
        d.process_frame(&mut l, &mut r);
        assert!((l - 0.4).abs() < 1e-6);
        assert!((r + 0.7).abs() < 1e-6);
    }

    #[test]
    fn silent_tail_does_not_denormal() {
        // Excite an echo, then run four seconds of silence. The
        // recursive in-loop filter states must flush to exactly zero
        // rather than lingering in the denormal range and stalling the
        // FPU on the audio thread.
        let fs = 48_000.0_f32;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.050,
            time_r_s: 0.050,
            feedback: 0.5,
            cross_feed: 0.0,
            lp_hz: 8_000.0,
            hp_hz: 60.0,
            mix: 1.0,
        });
        let mut l = 1.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        for _ in 0..(fs as usize * 4) {
            let mut lc = 0.0_f32;
            let mut rc = 0.0_f32;
            d.process_frame(&mut lc, &mut rc);
        }
        for &s in &[d.lp_state_l, d.lp_state_r, d.hp_state_l, d.hp_state_r] {
            assert!(
                s == 0.0 || s.abs() >= f32::MIN_POSITIVE,
                "denormal filter state leaked: {s:e}"
            );
            assert_eq!(s, 0.0, "tail filter state not flushed to zero: {s:e}");
        }
    }

    #[test]
    fn a_long_running_delay_keeps_adjacent_samples_distinct() {
        let mut delay = Delay::new(48_000.0);
        delay.write = (1 << 25) + 481;
        delay.buf_l[1] = 0.75;
        assert_eq!(delay.read(true, 480.0), 0.75);
    }

    #[test]
    fn impulse_appears_after_delay_time() {
        let fs = 48_000.0;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.010,
            time_r_s: 0.010,
            feedback: 0.0,
            cross_feed: 0.0,
            mix: 1.0,
            ..DelayParams::default()
        });
        // Single-sample impulse on the input.
        let mut l = 1.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        let mut max_l = 0.0_f32;
        let mut peak_idx = 0;
        for i in 1..fs as usize {
            let mut l = 0.0;
            let mut r = 0.0;
            d.process_frame(&mut l, &mut r);
            if l.abs() > max_l {
                max_l = l.abs();
                peak_idx = i;
            }
            if i > 5_000 {
                break;
            }
        }
        // 10 ms = 480 samples. Allow a couple-sample slop for the
        // interpolator's group delay.
        assert!(
            (peak_idx as i64 - 480).abs() < 5,
            "peak at {peak_idx}, expected ~480"
        );
    }

    #[test]
    fn feedback_decays_over_time() {
        let fs = 48_000.0;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.05,
            time_r_s: 0.05,
            feedback: 0.5,
            cross_feed: 0.0,
            lp_hz: 8_000.0,
            hp_hz: 60.0,
            mix: 1.0,
        });
        let mut peaks: Vec<f32> = Vec::new();
        let mut l = 1.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        let mut local_peak: f32 = 0.0;
        for _ in 0..(fs as usize) {
            let mut l = 0.0;
            let mut r = 0.0;
            d.process_frame(&mut l, &mut r);
            local_peak = local_peak.max(l.abs());
            if peaks.len() < 6 && local_peak > 0.05 {
                peaks.push(local_peak);
                local_peak = 0.0;
            }
        }
        // Successive peaks should decrease.
        for i in 1..peaks.len() {
            assert!(
                peaks[i] <= peaks[i - 1] + 1e-3,
                "peak {i} = {} > peak {} = {}",
                peaks[i],
                i - 1,
                peaks[i - 1]
            );
        }
    }

    #[test]
    fn pingpong_cross_feed_swaps_channels() {
        let fs = 48_000.0;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.010,
            time_r_s: 0.010,
            feedback: 0.5,
            cross_feed: 1.0,
            lp_hz: 8_000.0,
            hp_hz: 60.0,
            mix: 1.0,
        });
        // Impulse on left only.
        let mut l = 1.0_f32;
        let mut r = 0.0_f32;
        d.process_frame(&mut l, &mut r);
        let mut first_echo_l = 0.0_f32;
        let mut first_echo_r = 0.0_f32;
        let mut second_echo_l = 0.0_f32;
        let mut second_echo_r = 0.0_f32;
        for i in 1..2_500 {
            let mut l = 0.0;
            let mut r = 0.0;
            d.process_frame(&mut l, &mut r);
            if (450..510).contains(&i) {
                first_echo_l = first_echo_l.max(l.abs());
                first_echo_r = first_echo_r.max(r.abs());
            }
            if (950..1010).contains(&i) {
                second_echo_l = second_echo_l.max(l.abs());
                second_echo_r = second_echo_r.max(r.abs());
            }
        }
        // First echo on L (the impulse's own delay), second echo on
        // R (after the cross-feed).
        assert!(
            first_echo_l > first_echo_r,
            "first echo L>R: {first_echo_l} vs {first_echo_r}"
        );
        assert!(
            second_echo_r > 0.05,
            "second echo R should be present: {second_echo_r}"
        );
    }

    /// Drive an impulse through with `feedback = 0`, `mix = 1` at
    /// 500 ms / 48 kHz = 24000 samples. The peak of the wet output
    /// should sit near sample 24000 with amplitude close to 1.0; the
    /// Hermite tap may smear the impulse slightly, so we allow
    /// +/-0.05 amplitude and +/-3 sample peak position.
    #[test]
    fn single_impulse_echo_amplitude_and_position() {
        let fs = 48_000.0_f32;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.500,
            time_r_s: 0.500,
            feedback: 0.0,
            cross_feed: 0.0,
            lp_hz: 20_000.0,
            hp_hz: 5.0,
            mix: 1.0,
        });
        let mut l = 1.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        let mut peak: f32 = 0.0;
        let mut peak_idx: usize = 0;
        for i in 1..30_000 {
            let mut lc = 0.0_f32;
            let mut rc = 0.0_f32;
            d.process_frame(&mut lc, &mut rc);
            if lc.abs() > peak {
                peak = lc.abs();
                peak_idx = i;
            }
        }
        let expected = 24_000_i64;
        assert!(
            (peak_idx as i64 - expected).abs() <= 3,
            "peak position {peak_idx} too far from {expected}"
        );
        assert!(
            (peak - 1.0).abs() <= 0.05,
            "impulse peak amplitude {peak} not near 1.0"
        );
    }

    /// At `feedback = 0.5`, repeated echoes should follow the
    /// geometric series 1.0, 0.5, 0.25, 0.125. The in-loop filters
    /// shave a little energy per pass, so we allow +/-0.05 abs.
    #[test]
    fn feedback_geometric_decay_amplitudes() {
        let fs = 48_000.0_f32;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.100,
            time_r_s: 0.100,
            feedback: 0.5,
            cross_feed: 0.0,
            // Open up the filters so they barely colour the loop.
            lp_hz: 20_000.0,
            hp_hz: 5.0,
            mix: 1.0,
        });
        // Impulse on left.
        let mut l = 1.0_f32;
        let mut r = 0.0_f32;
        d.process_frame(&mut l, &mut r);
        // 100 ms = 4800 samples. Echoes at ~4800, 9600, 14400, 19200.
        let centers = [4_800_usize, 9_600, 14_400, 19_200];
        let expected = [1.0_f32, 0.5, 0.25, 0.125];
        let mut peaks = [0.0_f32; 4];
        for i in 1..25_000 {
            let mut lc = 0.0_f32;
            let mut rc = 0.0_f32;
            d.process_frame(&mut lc, &mut rc);
            for (slot, &center) in centers.iter().enumerate() {
                if i + 1 >= center.saturating_sub(20) && i < center + 20 && lc.abs() > peaks[slot] {
                    peaks[slot] = lc.abs();
                }
            }
        }
        for (i, (got, want)) in peaks.iter().zip(expected.iter()).enumerate() {
            assert!(
                (got - want).abs() <= 0.05,
                "echo {i}: got {got}, want {want}"
            );
        }
    }

    /// Mix = 0 means dry pass-through; the delayed copy should not
    /// appear in the output regardless of how long we run.
    #[test]
    fn mix_zero_is_dry_passthrough() {
        let fs = 48_000.0_f32;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.010,
            time_r_s: 0.010,
            feedback: 0.5,
            cross_feed: 0.0,
            lp_hz: 20_000.0,
            hp_hz: 5.0,
            mix: 0.0,
        });
        let mut l = 1.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        assert!((l - 1.0).abs() < 1e-6);
        // After the impulse, output must remain silent (mix = 0).
        let mut max_after = 0.0_f32;
        for _ in 0..2_000 {
            let mut lc = 0.0_f32;
            let mut rc = 0.0_f32;
            d.process_frame(&mut lc, &mut rc);
            max_after = max_after.max(lc.abs()).max(rc.abs());
        }
        assert!(max_after < 1e-6, "mix=0 leaked wet signal: {max_after}");
    }

    /// Mix = 1 means wet-only: the *current* dry impulse must not
    /// appear in the same frame; only the delayed copy.
    #[test]
    fn mix_one_is_wet_only_no_dry_leak() {
        let fs = 48_000.0_f32;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.010,
            time_r_s: 0.010,
            feedback: 0.0,
            cross_feed: 0.0,
            lp_hz: 20_000.0,
            hp_hz: 5.0,
            mix: 1.0,
        });
        let mut l = 1.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        // Wet-only: the first frame's output should NOT contain the
        // dry impulse (the delayed copy hasn't arrived yet).
        assert!(l.abs() < 1e-3, "dry leaked into wet at mix=1: l={l}");
        assert!(r.abs() < 1e-3, "dry leaked into wet at mix=1: r={r}");
    }

    /// With `cross_feed = 1.0` and `feedback > 0`, an impulse on R
    /// only routes its echo to L. (Mirror of the existing L-only
    /// test.) The first echo from R's direct read still appears on R;
    /// the second echo (after one feedback pass) crosses to L.
    #[test]
    fn cross_feed_routes_r_to_l() {
        let fs = 48_000.0_f32;
        let mut d = Delay::new(fs);
        d.set_params(DelayParams {
            time_l_s: 0.010,
            time_r_s: 0.010,
            feedback: 0.5,
            cross_feed: 1.0,
            lp_hz: 8_000.0,
            hp_hz: 60.0,
            mix: 1.0,
        });
        let mut l = 0.0_f32;
        let mut r = 1.0_f32;
        d.process_frame(&mut l, &mut r);
        let mut first_echo_l = 0.0_f32;
        let mut first_echo_r = 0.0_f32;
        let mut second_echo_l = 0.0_f32;
        let mut second_echo_r = 0.0_f32;
        for i in 1..2_500 {
            let mut lc = 0.0_f32;
            let mut rc = 0.0_f32;
            d.process_frame(&mut lc, &mut rc);
            if (450..510).contains(&i) {
                first_echo_l = first_echo_l.max(lc.abs());
                first_echo_r = first_echo_r.max(rc.abs());
            }
            if (950..1010).contains(&i) {
                second_echo_l = second_echo_l.max(lc.abs());
                second_echo_r = second_echo_r.max(rc.abs());
            }
        }
        assert!(
            first_echo_r > first_echo_l,
            "first echo R>L: {first_echo_r} vs {first_echo_l}"
        );
        assert!(
            second_echo_l > 0.05,
            "second echo L should be present (cross-fed): {second_echo_l}"
        );
    }

    /// The feedback path runs through an LP filter. A high-frequency
    /// tone fed through the loop should decay faster than a low-
    /// frequency tone of the same input level over multiple passes.
    #[test]
    fn high_frequency_decays_faster_than_low_in_feedback() {
        let fs = 48_000.0_f32;
        let make = |lp_hz: f32| {
            let mut d = Delay::new(fs);
            d.set_params(DelayParams {
                time_l_s: 0.050,
                time_r_s: 0.050,
                feedback: 0.85,
                cross_feed: 0.0,
                lp_hz,
                hp_hz: 5.0,
                mix: 1.0,
            });
            d
        };
        let measure = |freq_hz: f32| -> f32 {
            let mut d = make(2_000.0);
            let step = 2.0 * std::f32::consts::PI * freq_hz / fs;
            // Drive a tone burst for 50 ms (one delay period) then
            // silence; measure energy of the late-tail (1000-2000 ms).
            let burst_n = (0.050 * fs) as usize;
            let mut phase = 0.0_f32;
            for _ in 0..burst_n {
                let mut lc = phase.sin();
                let mut rc = phase.sin();
                phase += step;
                d.process_frame(&mut lc, &mut rc);
            }
            // Silence to let echoes decay.
            for _ in 0..((fs as usize) - burst_n) {
                let mut lc = 0.0_f32;
                let mut rc = 0.0_f32;
                d.process_frame(&mut lc, &mut rc);
            }
            // Sum energy of late tail.
            let mut energy = 0.0_f32;
            for _ in 0..((fs as usize) / 2) {
                let mut lc = 0.0_f32;
                let mut rc = 0.0_f32;
                d.process_frame(&mut lc, &mut rc);
                energy += lc * lc;
            }
            energy
        };
        let low = measure(200.0);
        let high = measure(8_000.0);
        assert!(
            low > high * 4.0,
            "low ({low}) should outlast high ({high}) through the LP feedback"
        );
    }
}

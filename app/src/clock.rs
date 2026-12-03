//! Keeps the queue between the microphone and the cable short, although the two devices' clocks
//! tick at slightly different speeds (a USB headset is easily 0.02 % off). Left alone, the queue
//! and with it the delay slowly grow until they have to be cut, which is an audible skip.
//!
//! Instead, now and then a single sample is added or dropped, hidden by a short crossfade
//! (rubato's `Slip`), steering the queue towards its target.

use crate::denoiser;
use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Adjustable, FixedAsync, Resampler, Slip};
use std::error::Error;

/// Largest correction applied (0.1 %), well above real clock differences.
const MAX_CORRECTION: f64 = 0.001;
/// Correction per millisecond the queue is away from its target.
const CORRECTION_PER_MS: f64 = 0.0001;
/// How quickly the measured queue length follows changes; a small value ignores the jumps
/// caused by the devices delivering and taking audio in bursts.
const SMOOTHING: f64 = 0.02;

pub struct ClockMatch {
    slip: Slip<f32>,
    pending: Vec<f32>,
    output: Vec<f32>,
    target: f64,
    frames_per_ms: f64,
    average_queue: f64,
}

impl ClockMatch {
    /// `target` is the queue length, in frames, to hold just before new audio arrives.
    pub fn new(rate: u32, target: usize) -> Result<Self, Box<dyn Error>> {
        // One model hop at the playback rate, so audio arrives in exactly the chunks used here.
        let chunk = rate as usize * denoiser::HOP_LEN / denoiser::SAMPLE_RATE as usize;
        let slip = Slip::new(chunk, 1, FixedAsync::Input)?;
        Ok(Self {
            output: vec![0.0; slip.output_frames_max()],
            slip,
            pending: Vec::new(),
            target: target as f64,
            frames_per_ms: f64::from(rate) / 1000.0,
            average_queue: target as f64,
        })
    }

    /// Passes `samples` on to `emit`, slipping a sample now and then to steer `queued` (frames
    /// still waiting for playback) towards the target.
    pub fn push(
        &mut self,
        samples: &[f32],
        queued: usize,
        mut emit: impl FnMut(f32),
    ) -> Result<(), Box<dyn Error>> {
        self.average_queue += SMOOTHING * (queued as f64 - self.average_queue);
        let excess_ms = (self.average_queue - self.target) / self.frames_per_ms;
        let correction = (excess_ms * CORRECTION_PER_MS).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        // A ratio below 1 drops samples, shrinking the queue. Out-of-range values are clamped.
        let _ = self
            .slip
            .set_resample_ratio_relative(1.0 - correction, false);

        self.pending.extend_from_slice(samples);
        while self.pending.len() >= self.slip.input_frames_next() {
            let frames_in = self.slip.input_frames_next();
            let frames_out = self.output.len();
            let input = InterleavedSlice::new(&self.pending[..frames_in], 1, frames_in)?;
            let mut output = InterleavedSlice::new_mut(&mut self.output, 1, frames_out)?;
            let (read, written) = self.slip.process_into_buffer(&input, &mut output, None)?;
            self.pending.drain(..read);
            self.output[..written]
                .iter()
                .for_each(|&sample| emit(sample));
        }
        Ok(())
    }
}

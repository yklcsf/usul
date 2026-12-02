//! Mono processing chain: device rate -> model rate -> denoiser -> output device rate.

use crate::denoiser::{self, Denoiser};
use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use std::error::Error;

/// Resampler chunk length, as a fraction of a second (10 ms).
const CHUNKS_PER_SECOND: usize = 100;

pub struct Pipeline {
    denoiser: Denoiser,
    downsampler: Fft<f32>,
    upsampler: Fft<f32>,
    captured: Vec<f32>,
    model_in: Vec<f32>,
    model_out: Vec<f32>,
    hop_out: Vec<f32>,
    scratch: Vec<f32>,
}

impl Pipeline {
    pub fn new(
        denoiser: Denoiser,
        input_rate: u32,
        output_rate: u32,
    ) -> Result<Self, Box<dyn Error>> {
        let model_rate = denoiser::SAMPLE_RATE as usize;
        let downsampler = Fft::new(
            input_rate as usize,
            model_rate,
            input_rate as usize / CHUNKS_PER_SECOND,
            1,
            FixedSync::Input,
        )?;
        let upsampler = Fft::new(
            model_rate,
            output_rate as usize,
            model_rate / CHUNKS_PER_SECOND,
            1,
            FixedSync::Input,
        )?;
        let scratch_len = downsampler
            .output_frames_max()
            .max(upsampler.output_frames_max());

        Ok(Self {
            denoiser,
            downsampler,
            upsampler,
            captured: Vec::new(),
            model_in: Vec::new(),
            model_out: Vec::new(),
            hop_out: vec![0.0; denoiser::HOP_LEN],
            scratch: vec![0.0; scratch_len],
        })
    }

    /// Feeds captured mono samples; every finished output sample is passed to `emit`.
    /// With `denoise` off the voice passes through unchanged, so a call is never cut off.
    pub fn push(
        &mut self,
        samples: &[f32],
        denoise: bool,
        mut emit: impl FnMut(f32),
    ) -> Result<(), Box<dyn Error>> {
        self.captured.extend_from_slice(samples);

        while self.captured.len() >= self.downsampler.input_frames_next() {
            let (consumed, produced) =
                resample(&mut self.downsampler, &self.captured, &mut self.scratch)?;
            self.captured.drain(..consumed);
            self.model_in.extend_from_slice(&self.scratch[..produced]);
        }

        let hop = denoiser::HOP_LEN;
        while self.model_in.len() >= hop {
            if denoise {
                self.denoiser
                    .process_hop(&self.model_in[..hop], &mut self.hop_out)?;
            } else {
                self.hop_out.copy_from_slice(&self.model_in[..hop]);
            }
            self.model_in.drain(..hop);
            self.model_out.extend_from_slice(&self.hop_out);
        }

        while self.model_out.len() >= self.upsampler.input_frames_next() {
            let (consumed, produced) =
                resample(&mut self.upsampler, &self.model_out, &mut self.scratch)?;
            self.model_out.drain(..consumed);
            self.scratch[..produced]
                .iter()
                .for_each(|&sample| emit(sample));
        }
        Ok(())
    }
}

/// Runs one resampler chunk from the front of `input`; returns (frames read, frames written).
fn resample(
    resampler: &mut Fft<f32>,
    input: &[f32],
    output: &mut [f32],
) -> Result<(usize, usize), Box<dyn Error>> {
    let frames_in = resampler.input_frames_next();
    let frames_out = output.len();
    let input = InterleavedSlice::new(&input[..frames_in], 1, frames_in)?;
    let mut output = InterleavedSlice::new_mut(output, 1, frames_out)?;
    Ok(resampler.process_into_buffer(&input, &mut output, None)?)
}

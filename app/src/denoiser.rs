//! Streaming noise suppression with the AMD STLN model.
//!
//! Audio goes in and comes out in hops of `HOP_LEN` samples at `SAMPLE_RATE`.
//! Each hop slides a Hann-windowed `BLOCK_LEN` frame forward, the model turns the
//! frame's magnitude spectrum into a mask, and the masked frames are overlap-added.

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::io::Cursor;
use std::sync::Arc;
use tract_onnx::prelude::{
    Framework, InferenceModelExt, IntoTValue, ShapeFact, Tensor, TractError, TractResult,
    TypedSimplePlan, TypedSimpleState, tvec,
};

// Values from AMD's Default.anrcfg.
pub const SAMPLE_RATE: u32 = 16_000;
pub const HOP_LEN: usize = 128;
const BLOCK_LEN: usize = 512;
const FREQ_BINS: usize = BLOCK_LEN / 2 + 1;

// The mask settles at 0.5 for clean speech, halving the voice. Scaling it back
// and capping at 1 restores the original level without boosting anything.
const MASK_GAIN: f32 = 2.0;
const MASK_MAX: f32 = 1.0;

const MODEL_BYTES: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../models/amd/STLN_modelv2.onnx"
));

pub struct Denoiser {
    /// The model with its working memory, reused for every hop.
    model: TypedSimpleState,
    /// Positions of the spectrum and state among the model's inputs, and of the mask and new
    /// state among its outputs.
    spectrum_input: usize,
    mask_output: usize,
    state_shape: Vec<usize>,
    state: Vec<f32>,
    strength: f32,
    window: Vec<f32>,
    overlap_gain: f32,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    in_block: Vec<f32>,
    out_block: Vec<f32>,
    frame: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    magnitude: Vec<f32>,
}

impl Denoiser {
    pub fn new(strength: f32) -> TractResult<Self> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut Cursor::new(MODEL_BYTES))?
            .into_optimized()?;
        let input_shapes = (0..model.inputs.len())
            .map(|index| concrete_shape(&model.input_fact(index)?.shape))
            .collect::<TractResult<Vec<_>>>()?;
        let output_shapes = (0..model.outputs.len())
            .map(|index| concrete_shape(&model.output_fact(index)?.shape))
            .collect::<TractResult<Vec<_>>>()?;
        // The spectrum and the mask are the ones shaped like the spectrum.
        let spectrum_input =
            position_of_spectrum(&input_shapes).expect("model has a spectrum input");
        let mask_output = position_of_spectrum(&output_shapes).expect("model has a mask output");
        let state_shape = input_shapes[1 - spectrum_input].clone();
        let model = TypedSimplePlan::new(model)?.spawn()?;

        let window = periodic_hann(BLOCK_LEN);
        let overlap_gain = window.iter().sum::<f32>() / HOP_LEN as f32;
        let mut planner = RealFftPlanner::new();

        let mut denoiser = Self {
            state: vec![0.0; state_shape.iter().product()],
            state_shape,
            spectrum_input,
            mask_output,
            model,
            strength,
            window,
            overlap_gain,
            forward: planner.plan_fft_forward(BLOCK_LEN),
            inverse: planner.plan_fft_inverse(BLOCK_LEN),
            in_block: vec![0.0; BLOCK_LEN],
            out_block: vec![0.0; BLOCK_LEN],
            frame: vec![0.0; BLOCK_LEN],
            spectrum: vec![Complex::default(); FREQ_BINS],
            magnitude: vec![0.0; FREQ_BINS],
        };
        denoiser.warm_up()?;
        Ok(denoiser)
    }

    /// The first model run sets up memory and is far slower than the rest. Doing it here keeps
    /// that delay out of the audio thread, where it would cost a dropped buffer at startup.
    fn warm_up(&mut self) -> TractResult<()> {
        let mut output = vec![0.0; HOP_LEN];
        self.process_hop(&vec![0.0; HOP_LEN], &mut output)?;
        self.state.fill(0.0);
        self.in_block.fill(0.0);
        self.out_block.fill(0.0);
        Ok(())
    }

    /// Denoises one hop. The output lags the input by `BLOCK_LEN - HOP_LEN` samples.
    pub fn process_hop(&mut self, input: &[f32], output: &mut [f32]) -> TractResult<()> {
        self.in_block.copy_within(HOP_LEN.., 0);
        self.in_block[BLOCK_LEN - HOP_LEN..].copy_from_slice(input);

        for ((frame, sample), weight) in self.frame.iter_mut().zip(&self.in_block).zip(&self.window)
        {
            *frame = sample * weight;
        }
        self.forward
            .process(&mut self.frame, &mut self.spectrum)
            .expect("FFT sizes are fixed");
        for (magnitude, bin) in self.magnitude.iter_mut().zip(&self.spectrum) {
            *magnitude = bin.norm();
        }

        let spectrum = Tensor::from_shape(&[1, 1, FREQ_BINS], &self.magnitude)?.into_tvalue();
        let state = Tensor::from_shape(&self.state_shape, &self.state)?.into_tvalue();
        let inputs = if self.spectrum_input == 0 {
            tvec!(spectrum, state)
        } else {
            tvec!(state, spectrum)
        };
        let outputs = self.model.run(inputs)?;
        let mask = outputs[self.mask_output]
            .try_as_plain_ram()?
            .as_slice::<f32>()?;
        let new_state = outputs[1 - self.mask_output]
            .try_as_plain_ram()?
            .as_slice::<f32>()?;
        self.state.copy_from_slice(new_state);

        for (bin, &value) in self.spectrum.iter_mut().zip(mask) {
            *bin *= (value * MASK_GAIN).min(MASK_MAX).powf(self.strength);
        }
        // The inverse FFT requires purely real DC and Nyquist bins.
        self.spectrum[0].im = 0.0;
        self.spectrum[FREQ_BINS - 1].im = 0.0;
        self.inverse
            .process(&mut self.spectrum, &mut self.frame)
            .expect("FFT sizes are fixed");

        self.out_block.copy_within(HOP_LEN.., 0);
        self.out_block[BLOCK_LEN - HOP_LEN..].fill(0.0);
        // realfft leaves the inverse transform unnormalised.
        let scale = 1.0 / (BLOCK_LEN as f32 * self.overlap_gain);
        for (out, frame) in self.out_block.iter_mut().zip(&self.frame) {
            *out += frame * scale;
        }
        output.copy_from_slice(&self.out_block[..HOP_LEN]);
        Ok(())
    }
}

/// The model's tensors have fixed sizes; anything symbolic would be a different model.
fn concrete_shape(shape: &ShapeFact) -> TractResult<Vec<usize>> {
    shape
        .as_concrete()
        .map(<[usize]>::to_vec)
        .ok_or_else(|| TractError::msg("model has a variable tensor size"))
}

fn position_of_spectrum(shapes: &[Vec<usize>]) -> Option<usize> {
    shapes
        .iter()
        .position(|shape| shape.last() == Some(&FREQ_BINS))
}

fn periodic_hann(len: usize) -> Vec<f32> {
    (0..len)
        .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f32 / len as f32).cos())
        .collect()
}

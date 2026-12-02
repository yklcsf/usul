//! Streaming noise suppression with the AMD STLN model.
//!
//! Audio goes in and comes out in hops of `HOP_LEN` samples at `SAMPLE_RATE`.
//! Each hop slides a Hann-windowed `BLOCK_LEN` frame forward, the model turns the
//! frame's magnitude spectrum into a mask, and the masked frames are overlap-added.

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::TensorRef;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};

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
    session: Session,
    mask_output: String,
    state_output: String,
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
    pub fn new(strength: f32) -> ort::Result<Self> {
        let session = Session::builder(environment()?)?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .with_intra_threads(1)?
            .commit_from_memory(MODEL_BYTES)?;

        let state_shape = session
            .inputs()
            .iter()
            .filter_map(|input| input.dtype().tensor_shape())
            .find(|shape| shape.last() != Some(&(FREQ_BINS as i64)))
            .map(|shape| shape.iter().map(|&dim| dim as usize).collect::<Vec<_>>())
            .expect("model has a state input");
        let (mask_output, state_output) = split_outputs(&session);

        let window = periodic_hann(BLOCK_LEN);
        let overlap_gain = window.iter().sum::<f32>() / HOP_LEN as f32;
        let mut planner = RealFftPlanner::new();

        let mut denoiser = Self {
            state: vec![0.0; state_shape.iter().product()],
            state_shape,
            mask_output,
            state_output,
            session,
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
    fn warm_up(&mut self) -> ort::Result<()> {
        let mut output = vec![0.0; HOP_LEN];
        self.process_hop(&vec![0.0; HOP_LEN], &mut output)?;
        self.state.fill(0.0);
        self.in_block.fill(0.0);
        self.out_block.fill(0.0);
        Ok(())
    }

    /// Denoises one hop. The output lags the input by `BLOCK_LEN - HOP_LEN` samples.
    pub fn process_hop(&mut self, input: &[f32], output: &mut [f32]) -> ort::Result<()> {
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

        let outputs = self.session.run(ort::inputs![
            TensorRef::from_array_view(([1usize, 1, FREQ_BINS], &self.magnitude[..]))?,
            TensorRef::from_array_view((self.state_shape.clone(), &self.state[..]))?,
        ])?;
        let (_, mask) = outputs[self.mask_output.as_str()].try_extract_tensor::<f32>()?;
        let (_, new_state) = outputs[self.state_output.as_str()].try_extract_tensor::<f32>()?;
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

/// ONNX Runtime allows a single environment per process, even after the first one is dropped,
/// so it is created once and shared by every denoiser (for example after a restart).
fn environment() -> ort::Result<&'static Environment> {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment);
    }
    let environment = ort::environment::init().with_name("usul").build()?;
    Ok(ENVIRONMENT.get_or_init(|| environment))
}

/// Returns (mask output name, state output name). The mask is the one shaped like the spectrum.
fn split_outputs(session: &Session) -> (String, String) {
    let outputs = session.outputs();
    let mask = outputs
        .iter()
        .find(|output| {
            let last_dim = output
                .dtype()
                .tensor_shape()
                .and_then(|shape| shape.last().copied());
            last_dim == Some(FREQ_BINS as i64)
        })
        .expect("model has a mask output");
    let state = outputs
        .iter()
        .find(|output| output.name() != mask.name())
        .expect("model has a state output");
    (mask.name().to_owned(), state.name().to_owned())
}

fn periodic_hann(len: usize) -> Vec<f32> {
    (0..len)
        .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f32 / len as f32).cos())
        .collect()
}

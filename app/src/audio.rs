//! Captures the microphone, runs the pipeline and plays the result into the virtual cable.

use crate::config::Config;
use crate::denoiser::Denoiser;
use crate::pipeline::Pipeline;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, SampleFormat, Stream, SupportedStreamConfig};
use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Silence queued before playback starts, to absorb capture/playback timing jitter.
const TARGET_BUFFER_MS: u32 = 20;
/// When the queue grows past this (the two device clocks drift), it is trimmed back to the target.
const MAX_BUFFER_MS: u32 = 80;
/// Room in the queue beyond the maximum, so capture never has to drop samples.
const QUEUE_CAPACITY_MS: u32 = 500;
/// A microphone whose name contains this is the virtual cable itself; reading it would loop our own output.
const VIRTUAL_CABLE_VENDOR: &str = "VB-Audio";

/// The first fatal error raised on an audio thread, read by the tray.
type Failure = Arc<Mutex<Option<String>>>;

/// Keeps both audio streams alive; dropping it stops processing.
pub struct Engine {
    _input: Stream,
    _output: Stream,
    failure: Failure,
    pub input_name: String,
}

impl Engine {
    /// Starts processing. `denoise` can be flipped at any time; when off, the voice passes through.
    pub fn start(config: &Config, denoise: Arc<AtomicBool>) -> Result<Self, Box<dyn Error>> {
        let host = cpal::default_host();
        let input = find_input(&host, &config.input_device)?;
        let output = find_output(&host, &config.output_device)?;
        let input_name = device_name(&input);
        let output_name = device_name(&output);
        if input_name.contains(VIRTUAL_CABLE_VENDOR) {
            return Err(format!("Mikrofon olarak sanal kablo seçilemez: {input_name}").into());
        }

        let input_config = float_config(input.default_input_config()?, &input_name)?;
        let output_config = float_config(output.default_output_config()?, &output_name)?;
        let input_rate = input_config.sample_rate();
        let output_rate = output_config.sample_rate();
        let input_channels = usize::from(input_config.channels());
        let output_channels = usize::from(output_config.channels());

        let frames_for = |ms: u32| (output_rate * ms / 1000) as usize;
        let (mut producer, mut consumer) =
            rtrb::RingBuffer::<f32>::new(frames_for(QUEUE_CAPACITY_MS));
        for _ in 0..frames_for(TARGET_BUFFER_MS) {
            producer.push(0.0).expect("queue is larger than the target");
        }

        let failure = Failure::default();
        let mut pipeline = Pipeline::new(Denoiser::new(config.strength)?, input_rate, output_rate)?;
        let mut mono = Vec::new();
        let processing_failure = Arc::clone(&failure);
        let input_stream = input.build_input_stream(
            input_config.config(),
            move |data: &[f32], _| {
                mono.clear();
                mono.extend(
                    data.chunks(input_channels)
                        .map(|frame| frame.iter().sum::<f32>() / input_channels as f32),
                );
                // A full queue means playback stopped; dropping samples is the only option.
                let result = pipeline.push(&mono, denoise.load(Ordering::Relaxed), |sample| {
                    let _ = producer.push(sample);
                });
                if let Err(err) = result {
                    record(&processing_failure, format!("İşleme hatası: {err}"));
                }
            },
            record_fatal(Arc::clone(&failure), "Mikrofon"),
            None,
        )?;

        let (target, max) = (frames_for(TARGET_BUFFER_MS), frames_for(MAX_BUFFER_MS));
        let output_stream = output.build_output_stream(
            output_config.config(),
            move |data: &mut [f32], _| {
                let queued = consumer.slots();
                if queued > max
                    && let Ok(chunk) = consumer.read_chunk(queued - target)
                {
                    chunk.commit_all();
                }
                for frame in data.chunks_mut(output_channels) {
                    frame.fill(consumer.pop().unwrap_or(0.0));
                }
            },
            record_fatal(Arc::clone(&failure), "Sanal kablo"),
            None,
        )?;

        output_stream.play()?;
        input_stream.play()?;
        Ok(Self {
            _input: input_stream,
            _output: output_stream,
            failure,
            input_name,
        })
    }

    /// The reason processing stopped, if an audio thread hit a fatal error.
    pub fn failure(&self) -> Option<String> {
        self.failure.lock().ok()?.clone()
    }
}

/// Builds a stream error handler that keeps the first fatal error. Overruns are brief glitches
/// (Windows also flags one when capture starts) and a denied priority boost is not fatal.
fn record_fatal(
    failure: Failure,
    device: &'static str,
) -> impl FnMut(cpal::Error) + Send + 'static {
    move |err| {
        if !matches!(err.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
            record(&failure, format!("{device} hatası: {err}"));
        }
    }
}

fn record(failure: &Failure, message: String) {
    if let Ok(mut slot) = failure.lock() {
        slot.get_or_insert(message);
    }
}

fn find_input(host: &cpal::Host, name_part: &str) -> Result<Device, Box<dyn Error>> {
    if name_part.is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| "Varsayılan mikrofon bulunamadı.".into());
    }
    find_by_name(host.input_devices()?, name_part)
        .ok_or_else(|| format!("\"{name_part}\" adlı mikrofon bulunamadı.").into())
}

fn find_output(host: &cpal::Host, name_part: &str) -> Result<Device, Box<dyn Error>> {
    find_by_name(host.output_devices()?, name_part).ok_or_else(|| {
        format!("\"{name_part}\" bulunamadı. VB-CABLE kurulu mu? İndirme sayfası: https://vb-audio.com/Cable/").into()
    })
}

fn find_by_name(mut devices: impl Iterator<Item = Device>, name_part: &str) -> Option<Device> {
    let wanted = name_part.to_lowercase();
    devices.find(|device| device_name(device).to_lowercase().contains(&wanted))
}

fn device_name(device: &Device) -> String {
    device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_default()
}

/// Windows shared-mode streams are 32-bit float; anything else is reported instead of converted.
fn float_config(
    config: SupportedStreamConfig,
    name: &str,
) -> Result<SupportedStreamConfig, Box<dyn Error>> {
    if config.sample_format() == SampleFormat::F32 {
        Ok(config)
    } else {
        Err(format!(
            "{name}: desteklenmeyen ses biçimi {:?}",
            config.sample_format()
        )
        .into())
    }
}

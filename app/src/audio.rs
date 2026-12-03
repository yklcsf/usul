//! Captures the microphone, runs the pipeline and hands the result to the virtual cable.

use crate::cable::Cable;
use crate::clock::ClockMatch;
use crate::config::Config;
use crate::denoiser::Denoiser;
use crate::log;
use crate::pipeline::Pipeline;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, SampleFormat, Stream, SupportedStreamConfig};
use std::error::Error;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Audio kept waiting for playback just before each microphone packet arrives, so playback never
/// runs dry while waiting for the next one. Clock matching holds the queue around this length.
const TARGET_BUFFER_MS: u32 = 8;
/// Silence queued when playback starts. More than the target, because the first microphone audio
/// takes a moment to arrive; clock matching then brings the queue down to the target.
const STARTUP_BUFFER_MS: u32 = 20;
/// Safety net: if the queue still grows past this (playback stalled), it is trimmed to the target.
const MAX_BUFFER_MS: u32 = 40;
/// Room in the queue beyond the maximum, so capture never has to drop samples.
const QUEUE_CAPACITY_MS: u32 = 500;
/// A microphone whose name contains this is the virtual cable itself; reading it would loop our own output.
const VIRTUAL_CABLE_VENDOR: &str = "VB-Audio";
/// Shown when a device is missing; the tray keeps retrying until it is back.
const RECONNECT_HINT: &str = "Takılınca Usul kendiliğinden devam eder.";

/// The first fatal error raised on an audio thread, read by the tray.
type Failure = Arc<Mutex<Option<String>>>;

/// Keeps both audio streams alive; dropping it stops processing.
pub struct Engine {
    _input: Stream,
    _cable: Cable,
    failure: Failure,
    pub input_name: String,
}

impl Engine {
    /// Starts processing. `denoise` can be flipped at any time; when off, the voice passes through.
    pub fn start(config: &Config, denoise: Arc<AtomicBool>) -> Result<Self, Box<dyn Error>> {
        let host = cpal::default_host();
        let input = find_input(&host, &config.input_device)?;
        let input_name = stable_name(&device_name(&input));
        if input_name.contains(VIRTUAL_CABLE_VENDOR) {
            return Err(format!("Mikrofon olarak sanal kablo seçilemez: {input_name}").into());
        }

        let failure = Failure::default();
        let cable_failure = Arc::clone(&failure);
        let mut cable = Cable::open(
            &config.output_device,
            Box::new(move |message| record(&cable_failure, message)),
        )?;
        let input_config = float_config(input.default_input_config()?, &input_name)?;
        let input_rate = input_config.sample_rate();
        let output_rate = cable.rate;
        let input_channels = usize::from(input_config.channels());
        let output_channels = cable.channels;

        let frames_for = |ms: u32| (output_rate * ms / 1000) as usize;
        let (mut producer, mut consumer) =
            rtrb::RingBuffer::<f32>::new(frames_for(QUEUE_CAPACITY_MS));
        for _ in 0..frames_for(STARTUP_BUFFER_MS) {
            producer
                .push(0.0)
                .expect("queue is larger than the startup buffer");
        }

        let mut pipeline = Pipeline::new(Denoiser::new(config.strength)?, input_rate, output_rate)?;
        let mut clock = ClockMatch::new(output_rate, frames_for(TARGET_BUFFER_MS))?;
        let capacity = producer.buffer().capacity();
        let (mut mono, mut cleaned) = (Vec::new(), Vec::new());
        let processing_failure = Arc::clone(&failure);
        let input_stream = input.build_input_stream(
            input_config.config(),
            move |data: &[f32], _| {
                mono.clear();
                mono.extend(
                    data.chunks(input_channels)
                        .map(|frame| frame.iter().sum::<f32>() / input_channels as f32),
                );
                cleaned.clear();
                let queued = capacity - producer.slots();
                // A panic here would otherwise stop the voice silently; reporting it lets the
                // tray restart everything.
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    pipeline
                        .push(&mono, denoise.load(Ordering::Relaxed), |sample| {
                            cleaned.push(sample);
                        })
                        .and_then(|()| {
                            clock.push(&cleaned, queued, |sample| {
                                // A full queue means playback stopped; dropping is the only option.
                                let _ = producer.push(sample);
                            })
                        })
                }));
                match result {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => {
                        record(&processing_failure, format!("İşleme hatası: {err}"));
                    }
                    Err(_) => record(&processing_failure, log::CRASH_MESSAGE.to_owned()),
                }
            },
            record_fatal(Arc::clone(&failure), "Mikrofon"),
            None,
        )?;

        let (target, max) = (frames_for(TARGET_BUFFER_MS), frames_for(MAX_BUFFER_MS));
        cable.play(Box::new(move |data: &mut [f32]| {
            let queued = consumer.slots();
            if queued > max
                && let Ok(chunk) = consumer.read_chunk(queued - target)
            {
                chunk.commit_all();
            }
            for frame in data.chunks_mut(output_channels) {
                frame.fill(consumer.pop().unwrap_or(0.0));
            }
        }));
        input_stream.play()?;
        log::write(&format!(
            "microphone: {input_name}, {input_rate} Hz, {input_channels} channels"
        ));
        Ok(Self {
            _input: input_stream,
            _cable: cable,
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
/// (Windows also flags one when capture starts), a stream on the default device follows it
/// by itself, and a denied priority boost is not fatal.
fn record_fatal(
    failure: Failure,
    device: &'static str,
) -> impl FnMut(cpal::Error) + Send + 'static {
    move |err| match err.kind() {
        ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {}
        ErrorKind::DeviceNotAvailable => {
            record(&failure, format!("{device} çıkarıldı. {RECONNECT_HINT}"));
        }
        _ => record(&failure, format!("{device} hatası: {err}")),
    }
}

fn record(failure: &Failure, message: String) {
    if let Ok(mut slot) = failure.lock() {
        slot.get_or_insert(message);
    }
}

/// Real microphones, by their port-independent names (see `stable_name`).
pub fn microphones() -> Vec<String> {
    let Ok(devices) = cpal::default_host().input_devices() else {
        return Vec::new();
    };
    let mut names: Vec<String> = devices
        .map(|device| stable_name(&device_name(&device)))
        .filter(|name| !name.contains(VIRTUAL_CABLE_VENDOR))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Which of `names` the saved choice means: an exact match first, otherwise the first name that
/// contains it (settings written by older versions saved only the part before the brackets).
pub fn matching_name(names: &[String], wanted: &str) -> Option<usize> {
    let wanted = wanted.to_lowercase();
    let lower: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    lower
        .iter()
        .position(|name| *name == wanted)
        .or_else(|| lower.iter().position(|name| name.contains(&wanted)))
}

/// "EarPods (2- EarPods)" -> "EarPods (EarPods)". Windows numbers the bracketed part when the
/// same model shows up again, e.g. on another USB port; the rest tells similar devices apart,
/// such as "Mikrofon (Realtek Audio)" and "Mikrofon (USB Audio Device)".
fn stable_name(full_name: &str) -> String {
    let Some((name, detail)) = full_name.split_once(" (") else {
        return full_name.to_owned();
    };
    let unnumbered = detail.trim_start_matches(|c: char| c.is_ascii_digit());
    let detail = match unnumbered.strip_prefix("- ") {
        Some(rest) if unnumbered.len() < detail.len() => rest,
        _ => detail,
    };
    format!("{name} ({detail}")
}

fn find_input(host: &cpal::Host, wanted: &str) -> Result<Device, Box<dyn Error>> {
    if wanted.is_empty() {
        let device = host
            .default_input_device()
            .ok_or("Varsayılan mikrofon bulunamadı.")?;
        if device_name(&device).contains(VIRTUAL_CABLE_VENDOR) {
            return Err("Windows'un varsayılan mikrofonu sanal kablo. Usul'un menüsünden kullanılacak mikrofonu seç.".into());
        }
        return Ok(device);
    }
    let mut devices: Vec<Device> = host.input_devices()?.collect();
    let names: Vec<String> = devices
        .iter()
        .map(|device| stable_name(&device_name(device)))
        .collect();
    matching_name(&names, wanted)
        .map(|index| devices.swap_remove(index))
        .ok_or_else(|| format!("\"{wanted}\" adlı mikrofon bulunamadı. {RECONNECT_HINT}").into())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_name_drops_only_the_port_number() {
        assert_eq!(stable_name("EarPods (2- EarPods)"), "EarPods (EarPods)");
        assert_eq!(stable_name("EarPods (EarPods)"), "EarPods (EarPods)");
        assert_eq!(
            stable_name("Mikrofon (Realtek(R) Audio)"),
            "Mikrofon (Realtek(R) Audio)"
        );
        assert_eq!(
            stable_name("Mikrofon (12- USB Audio)"),
            "Mikrofon (USB Audio)"
        );
        assert_eq!(stable_name("Iriun"), "Iriun");
    }

    #[test]
    fn matching_name_prefers_exact_then_older_short_names() {
        let names = [
            "Mikrofon (Realtek Audio)".to_owned(),
            "Mikrofon (USB Audio Device)".to_owned(),
            "EarPods (EarPods)".to_owned(),
        ];
        assert_eq!(
            matching_name(&names, "mikrofon (usb audio device)"),
            Some(1)
        );
        assert_eq!(matching_name(&names, "EarPods"), Some(2));
        assert_eq!(matching_name(&names, "Konftel"), None);
    }
}

//! Plays the cleaned voice into the virtual cable.
//!
//! Audio played the usual way goes through the Windows mixer, where screen sharing and recording
//! apps can capture every program's sound; the voice would then reach them twice. The cable is
//! therefore opened in exclusive mode, which bypasses the mixer. If Windows refuses exclusive
//! access, the shared mixer is used so the voice still gets through.

use crate::log;
use std::error::Error;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_SHAREMODE,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE_ACTIVE, IAudioClient, IAudioRenderClient,
    IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    WAVEFORMATEXTENSIBLE_0, eRender,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

/// Windows' scheduling class for low-latency audio threads.
const MMCSS_TASK: PCWSTR = w!("Pro Audio");
/// How long the playback thread waits for the cable before checking whether it should stop.
const WAKE_TIMEOUT_MS: u32 = 200;
/// Buffer asked for in shared mode, in 100-nanosecond units (20 ms).
const SHARED_BUFFER_DURATION: i64 = 200_000;
/// Exclusive-mode buffer, in 100-nanosecond units (4 ms; Windows' default would be 10 ms).
/// Raised to the device's minimum if that is larger.
const EXCLUSIVE_PERIOD: i64 = 40_000;
/// Largest 24-bit sample value.
const INT24_MAX: f32 = 8_388_607.0;
const VB_CABLE_DOWNLOAD: &str = "https://vb-audio.com/Cable/";
const CABLE_BUSY: &str =
    "Sanal kabloyu başka bir program kullanıyor. Serbest kalınca Usul devam eder.";

/// Writes interleaved samples for the next stretch of playback.
pub type Fill = Box<dyn FnMut(&mut [f32]) + Send>;
/// Receives the reason playback stopped.
pub type OnError = Box<dyn Fn(String) + Send>;

/// A playing (or ready to play) cable. Dropping it stops playback.
pub struct Cable {
    pub rate: u32,
    pub channels: usize,
    start: Option<mpsc::Sender<Fill>>,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Cable {
    /// Opens the render device whose name contains `name_part`. Playback starts with `play`.
    pub fn open(name_part: &str, on_error: OnError) -> Result<Self, Box<dyn Error>> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (start_tx, start_rx) = mpsc::channel::<Fill>();
        let running = Arc::new(AtomicBool::new(true));
        let thread_running = Arc::clone(&running);
        let name_part = name_part.to_owned();
        // COM objects stay on the thread that created them.
        let thread = std::thread::spawn(move || {
            with_com(|| {
                let stream = match Stream::open(&name_part) {
                    Ok(stream) => stream,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                log::write(&format!(
                    "cable: {} mode, {} bit, {} Hz, {} channels",
                    if stream.exclusive {
                        "exclusive"
                    } else {
                        "shared"
                    },
                    stream.kind.container_bits(),
                    stream.rate,
                    stream.channels
                ));
                let _ = ready_tx.send(Ok((stream.rate, stream.channels)));
                let Ok(fill) = start_rx.recv() else { return };
                // A panic would otherwise end playback silently; reporting it lets the tray
                // restart everything.
                match panic::catch_unwind(AssertUnwindSafe(|| stream.run(fill, &thread_running))) {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => on_error(format!("Sanal kablo hatası: {err}")),
                    Err(_) => on_error(log::CRASH_MESSAGE.to_owned()),
                }
            })
        });
        let (rate, channels) = ready_rx.recv().map_err(|_| "Sanal kablo açılamadı.")??;
        Ok(Self {
            rate,
            channels,
            start: Some(start_tx),
            running,
            thread: Some(thread),
        })
    }

    pub fn play(&mut self, fill: Fill) {
        if let Some(start) = self.start.take() {
            let _ = start.send(fill);
        }
    }
}

impl Drop for Cable {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        self.start.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn with_com(body: impl FnOnce()) {
    // SAFETY: balanced with CoUninitialize below, after every COM object of `body` is dropped.
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    body();
    if initialized {
        unsafe { CoUninitialize() };
    }
}

/// How samples are stored in the cable's buffer.
#[derive(Clone, Copy)]
enum SampleKind {
    Float32,
    /// Packed into three bytes, as the virtual cable expects.
    Int24,
    Int16,
}

/// Formats tried for exclusive mode, best first.
const EXCLUSIVE_FORMATS: [SampleKind; 3] =
    [SampleKind::Float32, SampleKind::Int24, SampleKind::Int16];

impl SampleKind {
    fn container_bits(self) -> u16 {
        match self {
            SampleKind::Float32 => 32,
            SampleKind::Int24 => 24,
            SampleKind::Int16 => 16,
        }
    }

    fn wave_format(self, rate: u32, channels: u16, channel_mask: u32) -> WAVEFORMATEXTENSIBLE {
        let bits = self.container_bits();
        let block_align = channels * bits / 8;
        let sub_format = match self {
            SampleKind::Float32 => KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            SampleKind::Int24 | SampleKind::Int16 => KSDATAFORMAT_SUBTYPE_PCM,
        };
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: channels,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * u32::from(block_align),
                nBlockAlign: block_align,
                wBitsPerSample: bits,
                cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: bits,
            },
            dwChannelMask: channel_mask,
            SubFormat: sub_format,
        }
    }

    /// Converts `samples` into the device buffer at `out`.
    ///
    /// SAFETY: `out` must have room for `samples.len()` samples of this kind.
    unsafe fn write(self, samples: &[f32], out: *mut u8) {
        let len = samples.len();
        match self {
            SampleKind::Float32 => {
                let out = unsafe { std::slice::from_raw_parts_mut(out.cast::<f32>(), len) };
                out.copy_from_slice(samples);
            }
            SampleKind::Int24 => {
                let out = unsafe { std::slice::from_raw_parts_mut(out, len * 3) };
                for (o, &s) in out.as_chunks_mut::<3>().0.iter_mut().zip(samples) {
                    let value = (s.clamp(-1.0, 1.0) * INT24_MAX) as i32;
                    o.copy_from_slice(&value.to_le_bytes()[..3]);
                }
            }
            SampleKind::Int16 => {
                let out = unsafe { std::slice::from_raw_parts_mut(out.cast::<i16>(), len) };
                for (o, &s) in out.iter_mut().zip(samples) {
                    *o = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
                }
            }
        }
    }
}

/// An initialized, not yet started, render stream on the cable.
struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    event: HANDLE,
    exclusive: bool,
    kind: SampleKind,
    rate: u32,
    channels: usize,
}

impl Stream {
    fn open(name_part: &str) -> Result<Self, String> {
        let device = find_render_device(name_part)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| {
                format!("\"{name_part}\" bulunamadı. VB-CABLE kurulu mu? İndirme sayfası: {VB_CABLE_DOWNLOAD}")
            })?;
        Self::open_device(&device).map_err(|err| {
            // The cable's inputs share one pipe, so a program using "CABLE In 16ch" also
            // locks this one. The tray keeps retrying until it is free.
            if err.code() == AUDCLNT_E_DEVICE_IN_USE {
                CABLE_BUSY.to_owned()
            } else {
                err.to_string()
            }
        })
    }

    fn open_device(device: &IMMDevice) -> windows::core::Result<Self> {
        // SAFETY: plain COM calls; the mix format is copied and freed right away.
        unsafe {
            let mix = activate(device)?.GetMixFormat()?;
            let (rate, channels) = ((*mix).nSamplesPerSec, (*mix).nChannels);
            let channel_mask = if u32::from((*mix).wFormatTag) == WAVE_FORMAT_EXTENSIBLE {
                (*mix.cast::<WAVEFORMATEXTENSIBLE>()).dwChannelMask
            } else {
                0
            };
            CoTaskMemFree(Some(mix.cast_const().cast()));

            for kind in EXCLUSIVE_FORMATS {
                let format = kind.wave_format(rate, channels, channel_mask);
                if let Ok(stream) = Self::init(device, AUDCLNT_SHAREMODE_EXCLUSIVE, kind, &format) {
                    return Ok(stream);
                }
            }
            let format = SampleKind::Float32.wave_format(rate, channels, channel_mask);
            Self::init(
                device,
                AUDCLNT_SHAREMODE_SHARED,
                SampleKind::Float32,
                &format,
            )
        }
    }

    unsafe fn init(
        device: &IMMDevice,
        mode: AUDCLNT_SHAREMODE,
        kind: SampleKind,
        format: &WAVEFORMATEXTENSIBLE,
    ) -> windows::core::Result<Self> {
        let exclusive = mode == AUDCLNT_SHAREMODE_EXCLUSIVE;
        unsafe {
            // A client that failed to initialize cannot be retried, so each attempt gets its own.
            let client = activate(device)?;
            let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            let (duration, period) = if exclusive {
                let mut minimum = 0;
                client.GetDevicePeriod(None, Some(&mut minimum))?;
                let period = EXCLUSIVE_PERIOD.max(minimum);
                (period, period)
            } else {
                flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
                (SHARED_BUFFER_DURATION, 0)
            };
            let format_ptr = std::ptr::from_ref(format).cast::<WAVEFORMATEX>();
            client.Initialize(mode, flags, duration, period, format_ptr, None)?;
            let event = CreateEventW(None, false, false, None)?;
            client.SetEventHandle(event)?;
            Ok(Self {
                render: client.GetService()?,
                client,
                event,
                exclusive,
                kind,
                rate: format.Format.nSamplesPerSec,
                channels: usize::from(format.Format.nChannels),
            })
        }
    }

    fn run(&self, mut fill: Fill, running: &AtomicBool) -> windows::core::Result<()> {
        let mut task_index = 0;
        // SAFETY: plain COM calls on objects owned by this thread; buffers are written only
        // between GetBuffer and ReleaseBuffer, within the frame count asked for.
        unsafe {
            let priority = AvSetMmThreadCharacteristicsW(MMCSS_TASK, &mut task_index);
            let buffer_frames = self.client.GetBufferSize()?;
            self.render.GetBuffer(buffer_frames)?;
            self.render
                .ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
            self.client.Start()?;

            let mut samples = Vec::new();
            let result = loop {
                if !running.load(Ordering::Relaxed) {
                    break Ok(());
                }
                if WaitForSingleObject(self.event, WAKE_TIMEOUT_MS) != WAIT_OBJECT_0 {
                    continue;
                }
                // Exclusive mode refills the whole buffer on every wake-up; shared mode only
                // the part the mixer has already consumed.
                let frames = if self.exclusive {
                    buffer_frames
                } else {
                    match self.client.GetCurrentPadding() {
                        Ok(padding) => buffer_frames - padding,
                        Err(err) => break Err(err),
                    }
                };
                if frames == 0 {
                    continue;
                }
                samples.resize(frames as usize * self.channels, 0.0);
                fill(&mut samples);
                let buffer = match self.render.GetBuffer(frames) {
                    Ok(buffer) => buffer,
                    Err(err) => break Err(err),
                };
                self.kind.write(&samples, buffer);
                if let Err(err) = self.render.ReleaseBuffer(frames, 0) {
                    break Err(err);
                }
            };
            let _ = self.client.Stop();
            if let Ok(priority) = priority {
                let _ = AvRevertMmThreadCharacteristics(priority);
            }
            result
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the event was created in `init` and is used by nothing else.
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}

fn activate(device: &IMMDevice) -> windows::core::Result<IAudioClient> {
    // SAFETY: plain COM call.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

fn find_render_device(name_part: &str) -> windows::core::Result<Option<IMMDevice>> {
    let wanted = name_part.to_lowercase();
    // SAFETY: plain COM calls.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for index in 0..devices.GetCount()? {
            let device = devices.Item(index)?;
            let name = device
                .OpenPropertyStore(STGM_READ)?
                .GetValue(&PKEY_Device_FriendlyName)?
                .to_string();
            if name.to_lowercase().contains(&wanted) {
                return Ok(Some(device));
            }
        }
        Ok(None)
    }
}

//! A small text log next to the settings file, so a problem can be traced after it happened.
//! Only events are written (start, status changes, device formats, crashes), never per-sample data.

use crate::config;
use crate::version;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const LOG_FILE_NAME: &str = "usul.log";
/// The previous log, kept once when the current one grows past the limit.
const OLD_LOG_FILE_NAME: &str = "usul.old.log";
const MAX_LOG_BYTES: u64 = 1_000_000;
/// Shown when an audio thread crashed; the details are in the log.
pub const CRASH_MESSAGE: &str = "Beklenmeyen bir hata oldu, ayrıntılar günlükte.";

/// Keeps lines from different threads whole.
static WRITER: Mutex<()> = Mutex::new(());

pub fn path() -> io::Result<PathBuf> {
    Ok(config::dir()?.join(LOG_FILE_NAME))
}

/// Starts a new session in the log and records panics from any thread.
pub fn init() {
    if let Ok(path) = path()
        && fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES)
    {
        let _ = fs::rename(&path, path.with_file_name(OLD_LOG_FILE_NAME));
    }
    write(&format!("Usul {} started", version::text()));

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("crash: {info}"));
        default_hook(info);
    }));
}

pub fn write(message: &str) {
    let _guard = WRITER.lock();
    let Ok(path) = path() else { return };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {message}", timestamp());
    }
}

fn timestamp() -> String {
    let mut time: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: GetLocalTime only fills the struct it is given.
    unsafe { GetLocalTime(&mut time) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}

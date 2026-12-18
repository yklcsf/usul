// Release builds run without a console window; debug builds keep it for diagnostics.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod autostart;
mod cable;
mod clock;
mod config;
mod denoiser;
mod icon;
mod log;
mod pipeline;
mod tray;
mod version;

use std::process::ExitCode;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};

/// Named per Windows session, so each signed-in user can run their own copy.
const INSTANCE_MUTEX_NAME: &str = "Local\\Usul.SingleInstance";

fn main() -> ExitCode {
    if already_running() {
        show_message(
            "Usul zaten çalışıyor. Simgesi saatin yanında, gizli simgelerin arasında olabilir.",
        );
        return ExitCode::SUCCESS;
    }

    log::init();
    match tray::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            log::write(&format!("could not start: {err}"));
            show_message(&format!("Usul başlatılamadı: {err}"));
            ExitCode::FAILURE
        }
    }
}

/// Claims the instance mutex. It is never released: Windows frees it when the process exits.
fn already_running() -> bool {
    let name = wide(INSTANCE_MUTEX_NAME);
    // SAFETY: `name` is a valid NUL-terminated UTF-16 string that outlives the call.
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        GetLastError() == ERROR_ALREADY_EXISTS
    }
}

fn show_message(text: &str) {
    let (text, title) = (wide(text), wide("Usul"));
    // SAFETY: both strings are valid NUL-terminated UTF-16 and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// A NUL-terminated UTF-16 copy of `text`, as Windows APIs expect.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

//! "Start with Windows": a per-user Run entry that points at this program. No admin rights needed.
//!
//! Windows keeps a separate on/off flag for each entry (the Startup apps page of Settings and
//! Task Manager write it), so both are set together; otherwise an entry switched off there would
//! look enabled here but never run.

use crate::wide;
use std::io;
use std::ptr;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY,
    RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVAL_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "Usul";
/// Windows' "enabled" flag: a status byte followed by an empty timestamp.
const APPROVED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// In the status byte, the lowest bit marks an entry switched off.
const DISABLED_BIT: u8 = 1;

/// True when Windows will start this copy of the program at sign-in.
pub fn is_enabled() -> bool {
    let registered = match (read(RUN_KEY, RRF_RT_REG_SZ), command()) {
        (Some(stored), Ok(current)) => from_wide(&stored).eq_ignore_ascii_case(&current),
        _ => false,
    };
    let switched_off = read(APPROVAL_KEY, RRF_RT_REG_BINARY)
        .and_then(|flag| flag.first().copied())
        .is_some_and(|status| status & DISABLED_BIT != 0);
    registered && !switched_off
}

pub fn set(enabled: bool) -> io::Result<()> {
    if enabled {
        let command: Vec<u8> = wide(&command()?)
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        write(RUN_KEY, REG_SZ, &command)?;
        write(APPROVAL_KEY, REG_BINARY, &APPROVED)
    } else {
        delete(RUN_KEY)?;
        delete(APPROVAL_KEY)
    }
}

/// The quoted path of the running program, as Windows should launch it.
fn command() -> io::Result<String> {
    Ok(format!("\"{}\"", std::env::current_exe()?.display()))
}

fn write(key: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
    let (key, name) = (wide(key), wide(VALUE_NAME));
    let size = u32::try_from(data.len()).map_err(io::Error::other)?;
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call; `size` is the byte
    // length of `data`.
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            kind,
            data.as_ptr().cast(),
            size,
        )
    })
}

fn delete(key: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(VALUE_NAME));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        status => check(status),
    }
}

/// The raw bytes of our value under `key`, or `None` when it is missing or of another type.
fn read(key: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(VALUE_NAME));
    let query = |buffer: *mut u8, size: &mut u32| {
        // SAFETY: strings are NUL-terminated UTF-16 that outlive the call; `buffer` is either
        // null (size query) or has room for `size` bytes.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                ptr::null_mut(),
                buffer.cast(),
                size,
            )
        }
    };
    let mut size = 0;
    check(query(ptr::null_mut(), &mut size)).ok()?;
    let mut buffer = vec![0u8; size as usize];
    check(query(buffer.as_mut_ptr(), &mut size)).ok()?;
    buffer.truncate(size as usize);
    Some(buffer)
}

/// Decodes a REG_SZ value read as bytes.
fn from_wide(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .to_owned()
}

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

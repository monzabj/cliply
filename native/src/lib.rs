mod audio;
#[cfg(windows)]
mod desktop;
#[cfg(target_os = "linux")]
#[path = "desktop_linux.rs"]
mod desktop;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod portal;
mod ring;
use napi_derive::napi;
use std::{
    fs::{File, OpenOptions},
    path::Path,
    sync::OnceLock,
};

static LIBRARY_LOCK: OnceLock<File> = OnceLock::new();

#[napi]
pub fn lock_library(profile: String) -> napi::Result<()> {
    if LIBRARY_LOCK.get().is_some() {
        return Ok(());
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(Path::new(&profile).join("rust.lock"))?;
    file.try_lock()
        .map_err(|e| napi::Error::from_reason(e.to_string()))?;
    let _ = LIBRARY_LOCK.set(file);
    Ok(())
}

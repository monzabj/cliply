#![windows_subsystem = "windows"]
use anyhow::{bail, ensure, Context, Result};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
use eframe::egui::{self, Color32 as C};
use serde_json::{json, Value as J};
use std::{
    fs,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
#[path = "../../native/src/desktop.rs"]
mod desktop;
#[path = "../../native/src/ring.rs"]
mod ring;
mod store;
use store::*;
mod audio;
mod capture;
mod direct;
mod inputs;
mod player;
#[cfg(test)]
mod tests;
mod ui;
mod update;
mod video;
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn txt<'a>(v: &'a J, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn items(v: &J) -> &[J] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn ff() -> Command {
    let path = std::env::current_exe()
        .unwrap()
        .with_file_name("ffmpeg.exe");
    let mut c = Command::new(if path.exists() {
        path
    } else {
        PathBuf::from("ffmpeg.exe")
    });
    c.creation_flags(0x08000000)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .stdin(Stdio::null());
    c
}
fn ff_run(c: &mut Command) -> Result<()> {
    let out = c.output()?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(420)
            .collect::<String>()
    );
    Ok(())
}
fn probe(p: &Path) -> Result<(f64, u32, u32)> {
    let out = ff().args(["-loglevel", "info", "-i"]).arg(p).output()?;
    let s = String::from_utf8_lossy(&out.stderr);
    let parts: Vec<_> = s
        .split("Duration: ")
        .nth(1)
        .context("Duración desconocida")?
        .split(',')
        .next()
        .unwrap()
        .split(':')
        .filter_map(|q| q.parse::<f64>().ok())
        .collect();
    ensure!(parts.len() == 3, "Video incompleto");
    let video = s.split("Video: ").nth(1).context("Sin video")?;
    let (w, h) = video
        .split([',', ' ', '\r', '\n'])
        .find_map(|f| {
            let (x, y) = f.split_once('x')?;
            let w = x.parse::<u32>().ok()?;
            let h = y.parse::<u32>().ok()?;
            (w > 0 && h > 0).then_some((w, h))
        })
        .context("Resolución desconocida")?;
    Ok((parts[0] * 3600. + parts[1] * 60. + parts[2], w, h))
}
static JOBS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn pending() -> bool {
    JOBS.load(std::sync::atomic::Ordering::Acquire) != 0
}
fn job(tx: Sender<String>, f: impl FnOnce() -> Result<String> + Send + 'static) {
    JOBS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    thread::spawn(move || {
        struct Job;
        impl Drop for Job {
            fn drop(&mut self) {
                JOBS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            }
        }
        let _job = Job;
        let res = f().unwrap_or_else(|e| format!("Error · {e:#}"));
        let _ = tx.send(res);
    });
}
fn guard_profile() -> Result<()> {
    use windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};
    if std::env::var_os("CLIPPER_TEST_DATA").is_some() {
        return Ok(());
    }
    let mut other = false;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as _,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e);
        while ok.is_ok() {
            let n = e
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(e.szExeFile.len());
            if e.th32ProcessID != std::process::id()
                && String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case("clipper.exe")
            {
                other = true;
                break;
            }
            ok = Process32NextW(snap, &mut e);
        }
        let _ = CloseHandle(snap);
    }
    ensure!(!other,"Cerrá Clipper desde la bandeja antes de abrir la nueva versión para evitar cambios simultáneos en la biblioteca.");
    Ok(())
}
fn run() -> Result<()> {
    guard_profile()?;
    let c = cfg()?;
    fs::create_dir_all(root(&c))?;
    fs::create_dir_all(profile())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(profile().join("rust.lock"))?;
    lock.try_lock().context("Clipper Rust ya está abierto")?;
    let icon = image::load_from_memory(include_bytes!("../../build/icon.ico"))?.to_rgba8();
    let icon = egui::IconData {
        width: icon.width(),
        height: icon.height(),
        rgba: icon.into_raw(),
    };
    let options = eframe::NativeOptions {
        vsync: true,
        viewport: egui::ViewportBuilder::default()
            .with_title("Clipper")
            .with_icon(icon.clone())
            .with_min_inner_size([720., 480.])
            .with_inner_size(
                if std::env::var_os("CLIPPER_TEST_SCREEN").is_some()
                    && std::env::var_os("CLIPPER_TEST_SMALL").is_some()
                {
                    [720., 480.]
                } else {
                    if std::env::var_os("CLIPPER_TEST_SCREEN").is_some()
                        && std::env::var_os("CLIPPER_TEST_WIDE").is_some()
                    {
                        [1920., 1040.]
                    } else {
                        [1210., 760.]
                    }
                },
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Clipper Rust",
        options,
        Box::new(move |cc| Ok(Box::new(ui::Host::new(cc, c, icon)?))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        let _ = fs::write(profile().join("rust-error.log"), format!("{e:#}"));
        if std::env::var_os("CLIPPER_TEST_DATA").is_none() {
            rfd::MessageDialog::new()
                .set_title("Clipper")
                .set_description(format!("{e:#}"))
                .show();
        }
        std::process::exit(1)
    }
}
static ENGLISH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn language(c: &J) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let en = match txt(c, "language") {
        "en" => true,
        "es" => false,
        _ => unsafe { GetUserDefaultUILanguage() & 0x3ff != 10 },
    };
    ENGLISH.store(en, std::sync::atomic::Ordering::Relaxed);
}
fn tr(es: &'static str, en: &'static str) -> &'static str {
    if ENGLISH.load(std::sync::atomic::Ordering::Relaxed) {
        en
    } else {
        es
    }
}

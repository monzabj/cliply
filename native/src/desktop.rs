#[cfg(feature = "node")]
use napi_derive::napi;
use std::{mem::size_of, path::Path, ptr};
use windows::{
    core::{w, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, LPARAM, RECT},
        Graphics::{Dxgi::*, Gdi::*},
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Threading::*,
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId},
    },
};

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg_attr(feature = "node", napi(object))]
#[derive(Clone, Debug)]
pub struct Monitor {
    pub device_path: String,
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub output_idx: Option<u32>,
}

// ddagrab uses the default adapter. Preserve its actual indices even when
// an intermediate output is detached or temporarily unavailable.
fn outputs() -> Vec<(HMONITOR, u32)> {
    let mut result = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return result;
        };
        let Ok(adapter) = factory.EnumAdapters1(0) else {
            return result;
        };
        for index in 0..32 {
            let Ok(output) = adapter.EnumOutputs(index) else {
                break;
            };
            if let Ok(desc) = output.GetDesc() {
                if desc.AttachedToDesktop.as_bool() {
                    result.push((desc.Monitor, index))
                }
            }
        }
    }
    result
}

struct Enumeration {
    outputs: Vec<(HMONITOR, u32)>,
    monitors: Vec<Monitor>,
}

unsafe extern "system" fn visit(handle: HMONITOR, _: HDC, _: *mut RECT, context: LPARAM) -> BOOL {
    // EnumDisplayMonitors invokes this callback synchronously on the calling thread.
    let state = &mut *(context.0 as *mut Enumeration);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(handle, &mut info.monitorInfo).as_bool() {
        return BOOL(1);
    }
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    if EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut device, 1).as_bool() {
        let rect = info.monitorInfo.rcMonitor;
        state.monitors.push(Monitor {
            device_path: text(&device.DeviceID),
            label: text(&device.DeviceString),
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
            output_idx: state
                .outputs
                .iter()
                .find(|(m, _)| *m == handle)
                .map(|(_, i)| *i),
        });
    }
    BOOL(1)
}

#[cfg_attr(feature = "node", napi)]
pub fn monitors() -> Vec<Monitor> {
    let mut state = Enumeration {
        outputs: outputs(),
        monitors: Vec::new(),
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM(&mut state as *mut _ as isize),
        );
    }
    state.monitors
}

fn description(path: PCWSTR) -> Option<String> {
    unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path, None, size, data.as_mut_ptr().cast()).ok()?;
        let mut value = ptr::null_mut();
        let mut len = 0;
        if !VerQueryValueW(
            data.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut value,
            &mut len,
        )
        .as_bool()
            || len < 4
        {
            return None;
        }
        let [lang, page] = ptr::read_unaligned(value.cast::<[u16; 2]>());
        let key: Vec<u16> = format!("\\StringFileInfo\\{lang:04x}{page:04x}\\FileDescription\0")
            .encode_utf16()
            .collect();
        if !VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut value,
            &mut len,
        )
        .as_bool()
            || len == 0
        {
            return None;
        }
        let name = text(std::slice::from_raw_parts(
            value.cast::<u16>(),
            len as usize,
        ));
        (!name.is_empty()).then_some(name)
    }
}

#[cfg_attr(feature = "node", napi)]
pub fn foreground(last_pid: u32) -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        if pid == last_pid {
            return Some(String::new());
        }
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32 - 1;
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let query = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_FORMAT(0),
                PWSTR(path.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(process);
            if query.is_ok() {
                let name = description(PCWSTR(path.as_ptr())).unwrap_or_else(|| {
                    Path::new(&text(&path))
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
                return Some(format!("{pid}:{name}"));
            }
        }
        GetWindowTextW(hwnd, &mut path);
        Some(format!("{pid}:{}", text(&path)))
    }
}

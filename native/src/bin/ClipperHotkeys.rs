#![windows_subsystem = "windows"]

use std::{
    io::{self, Write},
    mem::size_of,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    core::w,
    Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL},
        UI::{
            Input::{KeyboardAndMouse::GetAsyncKeyState, *},
            WindowsAndMessaging::*,
        },
    },
};

const F1: u16 = 0x70;
const F24: u16 = 0x87;
// Left and right Shift, Control, Alt and Windows keys.
const MODIFIERS: [i32; 8] = [0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0x5b, 0x5c];

struct Hotkeys {
    enabled: [bool; 24],
    held: [bool; 24],
    modifiers: [bool; 8],
}

impl Hotkeys {
    fn key(&mut self, key: RAWKEYBOARD) -> Option<u16> {
        let released = key.Flags & RI_KEY_BREAK as u16 != 0;
        let right = key.Flags & RI_KEY_E0 as u16 != 0;
        let modifier = match key.VKey {
            0x10 => Some(usize::from(key.MakeCode == 0x36)),
            0x11 => Some(2 + usize::from(right)),
            0x12 => Some(4 + usize::from(right)),
            0x5b => Some(6),
            0x5c => Some(7),
            _ => MODIFIERS
                .iter()
                .position(|&code| code == i32::from(key.VKey)),
        };
        if let Some(index) = modifier {
            self.modifiers[index] = !released;
            return None;
        }
        if !(F1..=F24).contains(&key.VKey) {
            return None;
        }
        let index = (key.VKey - F1) as usize;
        let repeated = self.held[index];
        self.held[index] = !released;
        (self.enabled[index] && !released && !repeated && !self.modifiers.contains(&true))
            .then_some(key.VKey)
    }
}

// Match a foreground window that covers its monitor, including borderless
// fullscreen. The desktop, taskbar and Clipper itself never use this listener.
fn fullscreen_foreground(clipper_pid: u32) -> bool {
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0
            || pid == clipper_pid
            || window == GetShellWindow()
            || window == GetDesktopWindow()
        {
            return false;
        }
        let mut bounds = RECT::default();
        if GetWindowRect(window, &mut bounds).is_err() {
            return false;
        }
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONULL),
            &mut monitor,
        )
        .as_bool()
        {
            return false;
        }
        let screen = monitor.rcMonitor;
        bounds.left <= screen.left
            && bounds.top <= screen.top
            && bounds.right >= screen.right
            && bounds.bottom >= screen.bottom
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let clipper_pid = args
        .next()
        .ok_or("missing Clipper process ID")?
        .parse::<u32>()?;
    let mut keys = Hotkeys {
        enabled: [false; 24],
        held: std::array::from_fn(|index| unsafe {
            GetAsyncKeyState(i32::from(F1) + index as i32) < 0
        }),
        modifiers: MODIFIERS.map(|key| unsafe { GetAsyncKeyState(key) < 0 }),
    };
    for text in args {
        let key = text.parse::<u16>()?;
        if (F1..=F24).contains(&key) {
            keys.enabled[(key - F1) as usize] = true;
        }
    }
    if clipper_pid == 0 || !keys.enabled.contains(&true) {
        return Err("no fullscreen shortcuts".into());
    }
    // The stdin pipe is owned by Clipper. Its closure also stops this process
    // after an unexpected exit of the main app.
    std::thread::spawn(|| {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        std::process::exit(0);
    });
    unsafe {
        let window = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!(""),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )?;
        RegisterRawInputDevices(
            &[RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 6,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: window,
            }],
            size_of::<RAWINPUTDEVICE>() as u32,
        )?;
        let mut output = io::stdout().lock();
        writeln!(output, "ready")?;
        output.flush()?;
        let mut message = MSG::default();
        loop {
            let result = GetMessageW(&mut message, Some(window), 0, 0).0;
            if result <= 0 {
                return if result == 0 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error().into())
                };
            }
            if message.message == WM_INPUT {
                let mut raw = RAWINPUT::default();
                let mut bytes = size_of::<RAWINPUT>() as u32;
                let read = GetRawInputData(
                    HRAWINPUT(message.lParam.0 as _),
                    RID_INPUT,
                    Some((&raw mut raw).cast()),
                    &mut bytes,
                    size_of::<RAWINPUTHEADER>() as u32,
                );
                if read != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 {
                    if let Some(key) = keys.key(raw.data.keyboard) {
                        if !MODIFIERS.iter().any(|&key| GetAsyncKeyState(key) < 0)
                            && fullscreen_foreground(clipper_pid)
                        {
                            let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
                            writeln!(output, "{key} {time}")?;
                            output.flush()?;
                        }
                    }
                }
            }
            DispatchMessageW(&message);
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(key: u16, released: bool) -> RAWKEYBOARD {
        RAWKEYBOARD {
            VKey: key,
            Flags: if released { RI_KEY_BREAK as u16 } else { 0 },
            ..Default::default()
        }
    }

    #[test]
    fn emits_only_configured_unmodified_first_presses() {
        let f8 = F1 + 7;
        let mut keys = Hotkeys {
            enabled: [false; 24],
            held: [false; 24],
            modifiers: [false; 8],
        };
        keys.enabled[7] = true;
        assert_eq!(keys.key(input(F1, false)), None);
        assert_eq!(keys.key(input(0x41, false)), None);
        assert_eq!(keys.key(input(0x11, false)), None);
        assert_eq!(keys.key(input(f8, false)), None);
        assert_eq!(keys.key(input(0x11, true)), None);
        assert_eq!(keys.key(input(f8, false)), None);
        assert_eq!(keys.key(input(f8, true)), None);
        assert_eq!(keys.key(input(f8, false)), Some(f8));
        assert_eq!(keys.key(input(f8, false)), None);
        assert_eq!(keys.key(input(f8, true)), None);
        assert_eq!(keys.key(input(f8, false)), Some(f8));
    }
}

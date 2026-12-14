//! Relative mouse deltas for the optional full-screen input track.
use windows::{
    core::w,
    Win32::{
        Foundation::HWND,
        UI::{Input::*, WindowsAndMessaging::*},
    },
};
const SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;
fn current() -> Option<RAWINPUTDEVICE> {
    let mut devices = [RAWINPUTDEVICE::default(); 32];
    let mut count = devices.len() as u32;
    let n = unsafe { GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut count, SIZE) };
    devices
        .get(..n as usize)?
        .iter()
        .find(|d| d.usUsagePage == 1 && d.usUsage == 2)
        .copied()
}
pub struct Mouse {
    window: HWND,
    previous: Option<RAWINPUTDEVICE>,
}
impl Mouse {
    pub fn open() -> Option<Self> {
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
            )
            .ok()?;
            let mouse = Self {
                window,
                previous: current(),
            };
            RegisterRawInputDevices(
                &[RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: window,
                }],
                SIZE,
            )
            .ok()?;
            Some(mouse)
        }
    }
    pub fn sample(&self) -> [i64; 3] {
        let mut out = [0; 3];
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(
                &mut message,
                Some(self.window),
                WM_INPUT,
                WM_INPUT,
                PM_REMOVE,
            )
            .as_bool()
            {
                let mut input = RAWINPUT::default();
                let mut size = size_of::<RAWINPUT>() as u32;
                let read = GetRawInputData(
                    HRAWINPUT(message.lParam.0 as _),
                    RID_INPUT,
                    Some((&raw mut input).cast()),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                );
                if read != u32::MAX && input.header.dwType == RIM_TYPEMOUSE.0 {
                    let m = input.data.mouse;
                    if m.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 == 0 {
                        out[0] += i64::from(m.lLastX);
                        out[1] += i64::from(m.lLastY);
                    }
                    let b = m.Anonymous.Anonymous;
                    if u32::from(b.usButtonFlags) & RI_MOUSE_WHEEL != 0 {
                        out[2] += i64::from(b.usButtonData as i16);
                    }
                }
                DispatchMessageW(&message);
            }
        }
        out
    }
}
impl Drop for Mouse {
    fn drop(&mut self) {
        unsafe {
            if current().is_some_and(|d| d.hwndTarget == self.window) {
                let previous = self.previous.unwrap_or(RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: HWND::default(),
                });
                let _ = RegisterRawInputDevices(&[previous], SIZE);
            }
            let _ = DestroyWindow(self.window);
        }
    }
}

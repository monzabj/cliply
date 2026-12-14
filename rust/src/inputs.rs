use super::*;
#[path = "mouse.rs"]
mod mouse;
use font8x8::UnicodeFonts;
use image::{Rgba, RgbaImage};
use imageproc::{drawing::*, rect::Rect};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering::*},
        Mutex,
    },
};
use windows::Win32::UI::Input::{KeyboardAndMouse::GetAsyncKeyState, XboxController::*};
#[derive(Clone, Default)]
pub struct History {
    frames: Arc<Mutex<VecDeque<(i64, J)>>>,
    stop: Arc<AtomicBool>,
}
fn axis(x: f64) -> f64 {
    if x.abs() < 0.10 {
        0.
    } else {
        (x.clamp(-1., 1.) * 50.).round() / 50.
    }
}
#[test]
fn saved_layout_and_device_selection() {
    let dir = tempfile::tempdir().unwrap();
    let row = json!({"inputsFile":"test.inputs.json","savedEdit":{"prefs":{"preset":"right","mode":"pad","controller":"10","skin":"ps"}}});
    let track = json!({"frames":[{"t":0,"state":{"pads":[{"id":0,"lt":0},{"id":10,"lt":255}],"keys":[87],"mouse":{"buttons":[4],"wheel":120,"dx":5,"dy":-5}}}]});
    atomic(&dir.path().join("test.inputs.json"), &track).unwrap();
    let mut m = Map::new(dir.path(), &row);
    assert_eq!(m.controllers(), vec![0, 10]);
    assert_eq!(m.prefs["x"], 1.0);
    let pressed = m.raster(1);
    m.prefs["controller"] = json!("0");
    assert_ne!(pressed.get_pixel(60, 5), m.raster(1).get_pixel(60, 5));
    m.prefs["mode"] = json!("kbm");
    for layout in ["sixty", "full", "gaming", "compact"] {
        m.prefs["keyboard"] = json!(layout);
        assert_ne!(
            m.raster(1).get_pixel(450, 170),
            m.raster(0).get_pixel(450, 170)
        );
    }
    assert_eq!(m.track, track);
}
fn dual(data: &[u8]) -> Option<J> {
    let simple = data.first() == Some(&1) && matches!(data.len(), 10 | 78);
    let offset = match data.first() {
        Some(1) if simple || data.len() >= 64 => 1,
        Some(49) if data.len() >= 78 => 2,
        _ => return None,
    };
    let d = &data[offset..];
    let i = if simple { 4 } else { 7 };
    let (a, b, c) = (d[i], d[i + 1], d[i + 2]);
    let mut mask = [1, 9, 8, 10, 2, 6, 4, 5, 0][(a & 15).min(8) as usize];
    for (v, bit, k) in [
        (a, 16, 16384),
        (a, 32, 4096),
        (a, 64, 8192),
        (a, 128, 32768),
        (b, 1, 256),
        (b, 2, 512),
        (b, 16, 32),
        (b, 32, 16),
        (b, 64, 64),
        (b, 128, 128),
    ] {
        if v & bit != 0 {
            mask |= k
        }
    }
    let xy = |n: usize| axis((d[n] as f64 - 128.) / 127.);
    let j = if simple { 7 } else { 4 };
    Some(
        json!({"id":10,"kind":"dualsense","buttons":mask,"lt":d[j],"rt":d[j+1],"lx":xy(0),"ly":-xy(1),"rx":xy(2),"ry":-xy(3),"extra":{"guide":c&1!=0,"touchpad":c&2!=0,"mute":!simple&&c&4!=0}}),
    )
}
fn held(k: i32) -> bool {
    unsafe { GetAsyncKeyState(k) < 0 }
}

impl History {
    pub fn start(seconds: i64) -> Self {
        let h = Self::default();
        let hist = h.clone();
        thread::spawn(move || {
            let mut mouse = None;
            let mut probe = 0;
            let mut hid = None;
            let mut ps = None;
            let mut connected = [true; 4];
            while !hist.stop.load(Relaxed) {
                let at = now();
                if at > probe {
                    probe = at + 2500;
                    connected = [true; 4];
                    if hid.is_none() {
                        hid = hidapi::HidApi::new().ok().and_then(|a| {
                            a.device_list()
                                .find(|d| {
                                    d.vendor_id() == 0x54c
                                        && matches!(d.product_id(), 0xce6 | 0xdf2)
                                        && d.usage() == 5
                                })
                                .and_then(|d| d.open_device(&a).ok())
                        });
                    }
                }
                let mut pads = vec![];
                if let Some(device) = &hid {
                    let mut raw = [0; 128];
                    for _ in 0..32 {
                        match device.read_timeout(&mut raw, 0) {
                            Ok(0) => break,
                            Ok(n) => ps = dual(&raw[..n]),
                            Err(_) => {
                                hid = None;
                                ps = None;
                                break;
                            }
                        }
                    }
                    if let Some(p) = &ps {
                        pads.push(p.clone())
                    }
                }
                for (i, on) in connected.iter_mut().enumerate() {
                    if !*on {
                        continue;
                    }
                    let mut st = XINPUT_STATE::default();
                    if unsafe { XInputGetState(i as u32, &mut st) } != 0 {
                        *on = false;
                        continue;
                    }
                    let g = st.Gamepad;
                    let a = |x: i16| axis(x as f64 / 32767.);
                    pads.push(json!({"id":i,"kind":"xinput","buttons":g.wButtons.0,"lt":g.bLeftTrigger,"rt":g.bRightTrigger,"lx":a(g.sThumbLX),"ly":a(g.sThumbLY),"rx":a(g.sThumbRX),"ry":a(g.sThumbRY)}));
                }
                let mut keys = vec![];
                let mut buttons = vec![];
                // Only collect gameplay keys while a full-screen game has focus.
                let mut movement = [0; 3];
                if fullscreen() {
                    if mouse.is_none() {
                        mouse = mouse::Mouse::open();
                    }
                    if let Some(m) = &mouse {
                        movement = m.sample();
                    }
                    keys.extend(
                        (48..=57)
                            .chain(65..=90)
                            .chain(112..=123)
                            .chain([8, 20, 186, 187, 188, 189, 190, 191, 192, 219, 220, 221, 222])
                            .chain([9, 13, 27, 32, 37, 38, 39, 40, 160, 161, 162, 163, 164, 165])
                            .filter(|k| held(*k)),
                    );
                    for (i, k) in [1, 2, 4, 5, 6].iter().enumerate() {
                        if held(*k) {
                            buttons.push(i)
                        }
                    }
                } else {
                    mouse = None;
                }
                let [dx, dy, wheel] = movement;
                let state = json!({"keys":keys,"pads":pads,"mouse":{"buttons":buttons,"dx":dx,"dy":dy,"wheel":wheel}});
                {
                    let mut q = hist.frames.lock().unwrap();
                    if movement != [0; 3] || q.back().is_none_or(|(_, prev)| *prev != state) {
                        q.push_back((at, state));
                    }
                    while q
                        .get(1)
                        .is_some_and(|(t, _)| *t < at - (seconds + 6) * 1000)
                    {
                        q.pop_front();
                    }
                }
                thread::sleep(Duration::from_millis(16));
            }
        });
        h
    }
    pub fn stop(&self) {
        self.stop.store(true, Relaxed)
    }
    pub fn save(&self, base: &Path, r: &mut J, start: i64, dur: f64) -> Result<()> {
        let frames = self.frames.lock().unwrap();
        if frames.is_empty() {
            return Ok(());
        }
        let mut selected = vec![];
        for (t, s) in frames.iter() {
            if *t <= start {
                selected.clear()
            }
            if *t > start + (dur * 1000.) as i64 {
                break;
            }
            selected.push(json!({"t":(t-start).max(0),"state":s}))
        }
        if selected.is_empty() {
            return Ok(());
        }
        let p = file(base, r, "fileName")?.with_extension("inputs.json");
        atomic(
            &p,
            &json!({"version":1,"frames":selected,"durationMs":(dur*1000.).round()as i64}),
        )?;
        r["inputsFile"] = json!(p.file_name().unwrap().to_string_lossy());
        Ok(())
    }
}
fn fullscreen() -> bool {
    use windows::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    unsafe {
        let w = GetForegroundWindow();
        let mut r = RECT::default();
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == 0
            || pid == std::process::id()
            || w == GetShellWindow()
            || GetWindowRect(w, &mut r).is_err()
        {
            return false;
        }
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONULL), &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.right >= m.right && r.top <= m.top && r.bottom >= m.bottom
    }
}
#[derive(Clone)]
pub struct Map {
    pub track: J,
    pub prefs: J,
    pub show: bool,
}
impl Map {
    pub fn new(base: &Path, r: &J) -> Self {
        let track = file(base, r, "inputsFile")
            .ok()
            .and_then(|p| read(&p).ok())
            .unwrap_or_default();
        let mut prefs = json!({"mode":"auto","controller":"auto","skin":"xbox","keyboard":"gaming","x":0.,"y":1.,"scale":38,"color":"#8cf5b5"});
        if let Some(o) = r["savedEdit"]["prefs"].as_object() {
            for (k, v) in o {
                prefs[k] = v.clone()
            }
        }
        if prefs["preset"] == "right" || prefs["preset"] == "left" {
            prefs["x"] = json!(if prefs["preset"] == "right" { 1. } else { 0. });
            prefs["y"] = json!(1.);
        } else if prefs["preset"].is_null() {
            prefs["preset"] = json!(if prefs["x"] == json!(0.) && prefs["y"] == json!(1.) {
                "left"
            } else {
                "free"
            });
        }
        Self {
            track,
            prefs,
            show: r["savedEdit"]["prefs"].is_object(),
        }
    }
    pub fn controllers(&self) -> Vec<u64> {
        let mut ids = Vec::new();
        for f in items(&self.track["frames"]) {
            for p in items(&f["state"]["pads"]) {
                if let Some(id) = p["id"].as_u64() {
                    if !ids.contains(&id) {
                        ids.push(id)
                    }
                }
            }
        }
        ids
    }
    pub fn index(&self, t: f64) -> usize {
        items(&self.track["frames"]).partition_point(|f| f["t"].as_f64().unwrap_or(0.) <= t * 1000.)
    }
    pub fn tint(&self) -> [u8; 3] {
        let s = txt(&self.prefs, "color").trim_start_matches('#');
        let n = u32::from_str_radix(s, 16).unwrap_or(0x8cf5b5);
        [(n >> 16) as u8, (n >> 8) as u8, n as u8]
    }
    pub fn raster(&self, index: usize) -> RgbaImage {
        let state = &items(&self.track["frames"])
            .get(index.wrapping_sub(1))
            .unwrap_or(&J::Null)["state"];
        let pads = items(&state["pads"]);
        let p = if let Ok(id) = txt(&self.prefs, "controller").parse::<u64>() {
            pads.iter().find(|pad| pad["id"] == id).unwrap_or(&J::Null)
        } else {
            pads.iter()
                .find(|p| {
                    p["buttons"].as_u64().unwrap_or(0) != 0
                        || ["lx", "ly", "rx", "ry", "lt", "rt"]
                            .iter()
                            .any(|k| p[k].as_f64().unwrap_or(0.).abs() > 0.1)
                })
                .or(pads.first())
                .unwrap_or(&J::Null)
        };
        let [r, g, b] = self.tint();
        let on = Rgba([r, g, b, 255]);
        let dark = Rgba([34, 39, 49, 244]);
        let white = Rgba([231, 235, 240, 255]);
        let mut img = RgbaImage::new(520, 252);
        let label = |im: &mut RgbaImage, x: i32, y: i32, text: &str, active: bool| {
            let mut x = x - text.len() as i32 * 8;
            for ch in text.chars() {
                if let Some(rows) = font8x8::BASIC_FONTS.get(ch) {
                    for (j, row) in rows.iter().enumerate() {
                        for k in 0..8 {
                            if row & (1 << k) != 0 {
                                draw_filled_rect_mut(
                                    im,
                                    Rect::at(x + k * 2, y - 8 + j as i32 * 2).of_size(2, 2),
                                    if active { dark } else { white },
                                );
                            }
                        }
                    }
                }
                x += 16;
            }
        };
        if self.prefs["mode"] == "pad"
            || (self.prefs["mode"] == "auto" && p.is_object() && items(&state["keys"]).is_empty())
        {
            let ps = self.prefs["skin"] == "ps";
            let basic = self.prefs["skin"] == "basic";
            let mask = p["buttons"].as_u64().unwrap_or(0);
            let body = if ps {
                Rgba([205, 210, 218, 248])
            } else {
                Rgba([15, 18, 25, 240])
            };
            draw_filled_rect_mut(&mut img, Rect::at(126, 62).of_size(268, 116), body);
            for (x, k, axis, btn) in [(116, "lt", "lx", 64), (404, "rt", "rx", 128)] {
                draw_filled_circle_mut(&mut img, (x, 136), 74, body);
                if !basic {
                    draw_filled_circle_mut(
                        &mut img,
                        (if x < 200 { x - 25 } else { x + 25 }, 190),
                        51,
                        body,
                    );
                }
                let f = p[k].as_f64().unwrap_or(0.) / 255.;
                draw_filled_rect_mut(&mut img, Rect::at(x - 64, 0).of_size(128, 28), dark);
                if f > 0. {
                    draw_filled_rect_mut(
                        &mut img,
                        Rect::at(x - 64, 0).of_size((128. * f).clamp(1., 128.) as u32, 28),
                        on,
                    )
                }
                let trigger = if ps {
                    if x == 116 {
                        "L2"
                    } else {
                        "R2"
                    }
                } else if x == 116 {
                    "LT"
                } else {
                    "RT"
                };
                label(&mut img, x, 14, trigger, f > 0.5);
                let shoulder = mask & if x == 116 { 256 } else { 512 } != 0;
                draw_filled_rect_mut(
                    &mut img,
                    Rect::at(x - 52, 32).of_size(104, 24),
                    if shoulder { on } else { dark },
                );
                label(
                    &mut img,
                    x,
                    44,
                    if ps {
                        if x == 116 {
                            "L1"
                        } else {
                            "R1"
                        }
                    } else if x == 116 {
                        "LB"
                    } else {
                        "RB"
                    },
                    shoulder,
                );
                let (sx, sy) = if x == 404 {
                    (332, 178)
                } else if ps {
                    (188, 178)
                } else {
                    (112, 111)
                };
                draw_filled_circle_mut(&mut img, (sx, sy), 32, dark);
                let dx = (p[axis].as_f64().unwrap_or(0.) * 12.) as i32;
                let dy =
                    (p[if x == 116 { "ly" } else { "ry" }].as_f64().unwrap_or(0.) * 12.) as i32;
                draw_filled_circle_mut(
                    &mut img,
                    (sx + dx, sy - dy),
                    18,
                    if mask & btn != 0 {
                        on
                    } else {
                        Rgba([96, 106, 121, 255])
                    },
                );
            }
            let (x, y) = if ps { (116, 110) } else { (185, 171) };
            for (x, y, k, title) in [
                (x - 24, y, 4, "<"),
                (x + 24, y, 8, ">"),
                (x, y - 24, 1, "^"),
                (x, y + 24, 2, "v"),
                (406, 144, 4096, if ps { "X" } else { "A" }),
                (440, 110, 8192, if ps { "O" } else { "B" }),
                (372, 110, 16384, if ps { "#" } else { "X" }),
                (406, 76, 32768, if ps { "^" } else { "Y" }),
                (194, 90, 32, "-"),
                (326, 90, 16, "+"),
            ] {
                let a = mask & k != 0;
                draw_filled_circle_mut(&mut img, (x, y), 16, if a { on } else { dark });
                label(&mut img, x, y, title, a)
            }
            for (x, k, title) in [
                (232, "touchpad", "T"),
                (264, "guide", "G"),
                (296, "mute", "M"),
            ] {
                let a = p["extra"][k] == true;
                draw_filled_circle_mut(&mut img, (x, 126), 15, if a { on } else { dark });
                label(&mut img, x, 126, title, a)
            }
        } else {
            let layout = txt(&self.prefs, "keyboard");
            let rows: &[&str] = match layout {
                "compact" => &["QWE", "ASD", "ZXC", " "],
                "gaming" => &["123456", "QWERTY", "ASDFGH", "ZXCVBN", " "],
                _ => &["QWE", "ASD", "ZXC", " "],
            };
            let w = 354 / rows[0].len() as i32;
            let h = if layout == "compact" { 52 } else { 41 };
            let top = 5;
            let mut button = |x: i32, y: i32, w: i32, h: i32, title: &str, a: bool| {
                draw_filled_rect_mut(
                    &mut img,
                    Rect::at(x, y).of_size((w - 3) as u32, (h - 3) as u32),
                    if a { on } else { dark },
                );
                label(&mut img, x + w / 2, y + h / 2, title, a)
            };
            let key = |k: i32| items(&state["keys"]).iter().any(|v| v == k);
            if matches!(layout, "sixty" | "full") {
                // Use key units to keep the staggered rows aligned in either layout.
                let unit = 24;
                let base = if layout == "full" { 40 } else { 4 };
                let height = (252 - base) / 5;
                let mut row = |i: i32, keys: &[(i32, &str, i32)]| {
                    let mut x = 4;
                    for &(code, name, units) in keys {
                        let width = units * unit / 4;
                        button(x, base + i * height, width, height, name, key(code));
                        x += width;
                    }
                };
                row(
                    0,
                    &[
                        (27, "E", 4),
                        (49, "1", 4),
                        (50, "2", 4),
                        (51, "3", 4),
                        (52, "4", 4),
                        (53, "5", 4),
                        (54, "6", 4),
                        (55, "7", 4),
                        (56, "8", 4),
                        (57, "9", 4),
                        (48, "0", 4),
                        (189, "-", 4),
                        (187, "=", 4),
                        (8, "BS", 8),
                    ],
                );
                row(
                    1,
                    &[
                        (9, "T", 6),
                        (81, "Q", 4),
                        (87, "W", 4),
                        (69, "E", 4),
                        (82, "R", 4),
                        (84, "T", 4),
                        (89, "Y", 4),
                        (85, "U", 4),
                        (73, "I", 4),
                        (79, "O", 4),
                        (80, "P", 4),
                        (219, "[", 4),
                        (221, "]", 4),
                        (220, "\\", 6),
                    ],
                );
                row(
                    2,
                    &[
                        (20, "CL", 7),
                        (65, "A", 4),
                        (83, "S", 4),
                        (68, "D", 4),
                        (70, "F", 4),
                        (71, "G", 4),
                        (72, "H", 4),
                        (74, "J", 4),
                        (75, "K", 4),
                        (76, "L", 4),
                        (186, ";", 4),
                        (222, "'", 4),
                        (13, "ENT", 9),
                    ],
                );
                row(
                    3,
                    &[
                        (160, "SH", 9),
                        (90, "Z", 4),
                        (88, "X", 4),
                        (67, "C", 4),
                        (86, "V", 4),
                        (66, "B", 4),
                        (78, "N", 4),
                        (77, "M", 4),
                        (188, ",", 4),
                        (190, ".", 4),
                        (191, "/", 4),
                        (161, "SH", 7),
                        (38, "^", 4),
                    ],
                );
                row(
                    4,
                    &[
                        (162, "CT", 8),
                        (164, "ALT", 9),
                        (32, "SPACE", 17),
                        (165, "ALT", 8),
                        (163, "CT", 6),
                        (37, "<", 4),
                        (40, "v", 4),
                        (39, ">", 4),
                    ],
                );
                if layout == "full" {
                    for i in 0..12 {
                        button(4 + i * 30, 1, 30, 36, &(i + 1).to_string(), key(112 + i))
                    }
                }
            } else {
                for (i, row) in rows.iter().enumerate() {
                    for (j, k) in row.chars().enumerate() {
                        let letter = k.to_string();
                        button(
                            5 + j as i32 * w,
                            top + i as i32 * h,
                            if k == ' ' { 350 } else { w },
                            h,
                            if k == ' ' { "SPACE" } else { &letter },
                            key(k as i32),
                        )
                    }
                }
                for (i, (k, name)) in [(160, "SHIFT"), (162, "CTRL"), (164, "ALT"), (9, "TAB")]
                    .iter()
                    .enumerate()
                {
                    button(4 + i as i32 * 90, 215, 90, 37, name, key(*k))
                }
            }
            let wheel = state["mouse"]["wheel"].as_i64().unwrap_or_default();
            for (i, (x, y, title)) in [
                (372, 4, "L"),
                (446, 4, "R"),
                (
                    408,
                    83,
                    if wheel > 0 {
                        "UP"
                    } else if wheel < 0 {
                        "DN"
                    } else {
                        "M"
                    },
                ),
                (372, 161, "M4"),
                (446, 161, "M5"),
            ]
            .iter()
            .enumerate()
            {
                button(
                    *x,
                    *y,
                    73,
                    76,
                    title,
                    (i == 2 && wheel != 0)
                        || items(&state["mouse"]["buttons"]).iter().any(|v| v == i),
                )
            }
            let delta =
                |key: &str| state["mouse"][key].as_f64().unwrap_or(0.).clamp(-60., 60.) as f32;
            let (x, y) = (delta("dx"), delta("dy"));
            if x != 0. || y != 0. {
                let length = x.hypot(y);
                let scale = 32. / length.max(8.);
                let to = (444. + x * scale, 120. + y * scale);
                draw_line_segment_mut(&mut img, (444., 120.), to, on);
                draw_filled_circle_mut(&mut img, (to.0 as i32, to.1 as i32), 4, on);
            }
        }
        img
    }
}

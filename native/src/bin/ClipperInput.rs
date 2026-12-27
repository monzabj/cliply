//! Linux counterpart of InputWorker.exe and ClipperHotkeys.exe.
//!
//! `ClipperInput inputs <parent>` prints full keyboard, mouse and controller
//! states. `ClipperInput hotkeys <parent> <vk>...` prints presses of the chosen
//! function keys, including while a game holds an exclusive keyboard grab.
//!
//! Keyboard and mouse come from XInput 2 raw events, so no access to
//! /dev/input is needed and Wayland windows stay private by design. Controllers
//! come from evdev, which the active session can normally read.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(error) = linux::run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(any(target_os = "linux", test))]
mod keys {
    /// X keycodes are evdev codes plus 8. Returns the Windows virtual key that
    /// existing input tracks and the on-screen keyboard use.
    pub fn virtual_key(keycode: u32) -> Option<u32> {
        let code = keycode.checked_sub(8)?;
        const TOP: &[u8] = b"QWERTYUIOP";
        const HOME: &[u8] = b"ASDFGHJKL";
        const BOTTOM: &[u8] = b"ZXCVBNM";
        Some(match code {
            1 => 27,
            2..=10 => code + 47,
            11 => 48,
            12 => 189,
            13 => 187,
            14 => 8,
            15 => 9,
            16..=25 => TOP[code as usize - 16].into(),
            26 => 219,
            27 => 221,
            28 => 13,
            29 => 162,
            30..=38 => HOME[code as usize - 30].into(),
            39 => 186,
            40 => 222,
            41 => 192,
            42 => 160,
            43 => 220,
            44..=50 => BOTTOM[code as usize - 44].into(),
            51 => 188,
            52 => 190,
            53 => 191,
            54 => 161,
            55 => 106,
            56 => 164,
            57 => 32,
            58 => 20,
            59..=68 => code + 53,
            69 => 144,
            70 => 145,
            71..=73 => code + 32,
            74 => 109,
            75..=77 => code + 25,
            78 => 107,
            79..=81 => code + 18,
            82 => 96,
            83 => 110,
            86 => 226,
            87 => 122,
            88 => 123,
            96 => 269,
            97 => 163,
            98 => 111,
            99 => 44,
            100 => 165,
            102 => 36,
            103 => 38,
            104 => 33,
            105 => 37,
            106 => 39,
            107 => 35,
            108 => 40,
            109 => 34,
            110 => 45,
            111 => 46,
            119 => 19,
            125 => 91,
            126 => 92,
            127 => 93,
            183..=194 => code - 59,
            _ => return None,
        })
    }

    pub fn is_modifier(key: u32) -> bool {
        matches!(key, 160..=165 | 91 | 92)
    }
}

#[cfg(any(target_os = "linux", test))]
mod pad {
    pub const SONY: u16 = 0x054c;
    const NINTENDO: u16 = 0x057e;

    #[derive(Clone, Copy, Default)]
    pub struct Range {
        pub min: i32,
        pub max: i32,
        pub present: bool,
    }

    impl Range {
        /// -1..1 with the same rounding and dead zone as the Windows worker.
        fn stick(self, value: i32) -> f64 {
            let half = (self.max as f64 - self.min as f64) / 2.0;
            if !self.present || half <= 0.0 {
                return 0.0;
            }
            let n = (value as f64 - self.min as f64) / half - 1.0;
            if n.abs() < 0.24 {
                0.0
            } else {
                (n.clamp(-1.0, 1.0) * 50.0).round() / 50.0
            }
        }
        fn trigger(self, value: i32) -> u8 {
            let span = self.max as f64 - self.min as f64;
            if !self.present || span <= 0.0 {
                return 0;
            }
            let n = ((value as f64 - self.min as f64) / span * 255.0).round() as u8;
            if n < 30 {
                0
            } else {
                n
            }
        }
    }

    #[derive(Default)]
    pub struct Pad {
        pub vendor: u16,
        pub product: u16,
        pub ranges: [Range; 18],
        pub values: [i32; 18],
        pub held: std::collections::BTreeSet<u16>,
    }

    impl Pad {
        /// XInput button bits, shared by every saved input track.
        pub fn buttons(&self) -> u32 {
            // xpad reports the printed X/Y letters; these two vendors' drivers
            // report the physical position instead.
            let positional = self.vendor == SONY || self.vendor == NINTENDO;
            let mut bits = 0;
            for &code in &self.held {
                bits |= match code {
                    304 => 4096,
                    305 => 8192,
                    307 if positional => 32768,
                    307 => 16384,
                    308 if positional => 16384,
                    308 => 32768,
                    310 => 256,
                    311 => 512,
                    314 => 32,
                    315 => 16,
                    317 => 64,
                    318 => 128,
                    544 => 1,
                    545 => 2,
                    546 => 4,
                    547 => 8,
                    _ => 0,
                };
            }
            match self.values[16] {
                v if v < 0 => bits |= 4,
                v if v > 0 => bits |= 8,
                _ => {}
            }
            match self.values[17] {
                v if v < 0 => bits |= 1,
                v if v > 0 => bits |= 2,
                _ => {}
            }
            bits
        }

        pub fn json(&self, id: usize) -> String {
            let stick = |axis: usize| self.ranges[axis].stick(self.values[axis]);
            // Older generic pads expose the right stick on Z/RZ and have digital triggers.
            let (rx, ry, analog) = if self.ranges[3].present {
                (3, 4, true)
            } else {
                (2, 5, false)
            };
            let trigger = |axis: usize, button: u16| {
                if analog && self.ranges[axis].present {
                    self.ranges[axis].trigger(self.values[axis])
                } else if self.held.contains(&button) {
                    255
                } else {
                    0
                }
            };
            let flip = |n: f64| if n == 0.0 { 0.0 } else { -n };
            let dualsense = self.vendor == SONY && matches!(self.product, 0x0ce6 | 0x0df2);
            let (id, kind, extra) = if dualsense {
                (
                    id + 16,
                    ",\"kind\":\"dualsense\"",
                    format!(
                        ",\"extra\":{{\"guide\":{},\"touchpad\":null,\"mute\":null}}",
                        self.held.contains(&316)
                    ),
                )
            } else {
                (id, "", String::new())
            };
            format!(
                "{{\"id\":{id}{kind},\"buttons\":{},\"lt\":{},\"rt\":{},\"lx\":{},\"ly\":{},\"rx\":{},\"ry\":{}{extra}}}",
                self.buttons(),
                trigger(2, 312),
                trigger(5, 313),
                stick(0),
                flip(stick(1)),
                stick(rx),
                flip(stick(ry)),
            )
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{
        keys::{is_modifier, virtual_key},
        pad::{Pad, Range},
    };
    use std::{
        collections::{BTreeMap, BTreeSet},
        error::Error,
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        os::{
            fd::{AsRawFd, RawFd},
            unix::fs::OpenOptionsExt,
        },
        path::PathBuf,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    use x11rb::{
        connection::Connection,
        protocol::{
            xinput::{self, ConnectionExt as _, XIEventMask},
            xproto::ConnectionExt as _,
            Event,
        },
        rust_connection::RustConnection,
    };

    type Outcome<T> = Result<T, Box<dyn Error>>;
    const RESCAN: Duration = Duration::from_secs(2);

    fn now_ms() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    }

    fn emit(line: &str) {
        let mut out = std::io::stdout().lock();
        // The parent closed the pipe: nobody is listening any more.
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            std::process::exit(0);
        }
    }

    fn ioctl_read(fd: RawFd, number: u32, data: &mut [u8]) -> bool {
        // _IOC(_IOC_READ, 'E', number, len)
        let request = (2u32 << 30) | ((data.len() as u32) << 16) | (0x45 << 8) | number;
        unsafe { libc::ioctl(fd, request as _, data.as_mut_ptr()) >= 0 }
    }

    fn open_pad(path: &PathBuf) -> Option<(File, Pad)> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .ok()?;
        let fd = file.as_raw_fd();
        let mut keys = [0u8; 96];
        // Only devices with a south face button are controllers. Everything
        // else, keyboards included, is closed without being read.
        if !ioctl_read(fd, 0x21, &mut keys) || keys[304 / 8] & 1 << (304 % 8) == 0 {
            return None;
        }
        let mut pad = Pad::default();
        let mut id = [0u8; 8];
        if ioctl_read(fd, 0x02, &mut id) {
            pad.vendor = u16::from_ne_bytes([id[2], id[3]]);
            pad.product = u16::from_ne_bytes([id[4], id[5]]);
        }
        let mut axes = [0u8; 8];
        ioctl_read(fd, 0x23, &mut axes);
        for axis in [0usize, 1, 2, 3, 4, 5, 16, 17] {
            let mut info = [0u8; 24];
            if axes[axis / 8] & 1 << (axis % 8) == 0
                || !ioctl_read(fd, 0x40 + axis as u32, &mut info)
            {
                continue;
            }
            let field = |i: usize| i32::from_ne_bytes(info[i * 4..i * 4 + 4].try_into().unwrap());
            pad.values[axis] = field(0);
            pad.ranges[axis] = Range {
                min: field(1),
                max: field(2),
                present: true,
            };
        }
        if !pad.ranges[0].present && !pad.ranges[16].present {
            return None;
        }
        let mut held = [0u8; 96];
        if ioctl_read(fd, 0x18, &mut held) {
            pad.held = (304..=547u16)
                .filter(|c| held[*c as usize / 8] & 1 << (c % 8) != 0)
                .collect();
        }
        Some((file, pad))
    }

    struct Pads {
        open: BTreeMap<PathBuf, (File, Pad)>,
        ignored: BTreeSet<PathBuf>,
        scanned: Option<Instant>,
    }

    impl Pads {
        fn scan(&mut self) {
            if self.scanned.is_some_and(|t| t.elapsed() < RESCAN) {
                return;
            }
            self.scanned = Some(Instant::now());
            let found: BTreeSet<PathBuf> = fs::read_dir("/dev/input")
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
                .map(|e| e.path())
                .collect();
            self.ignored.retain(|p| found.contains(p));
            self.open.retain(|p, _| found.contains(p));
            for path in found {
                if self.open.contains_key(&path) || self.ignored.contains(&path) {
                    continue;
                }
                match open_pad(&path) {
                    Some(pad) => {
                        self.open.insert(path, pad);
                    }
                    // udev can grant access a moment after the node appears,
                    // so only a readable device is ruled out for good.
                    None if File::open(&path).is_ok() => {
                        self.ignored.insert(path);
                    }
                    None => {}
                }
            }
        }

        fn read(&mut self) {
            self.open.retain(|_, (file, pad)| {
                // struct input_event on 64-bit: 16 bytes of time, type, code, value.
                let mut data = [0u8; 24 * 64];
                loop {
                    match file.read(&mut data) {
                        Ok(0) => return false,
                        Ok(n) => {
                            for event in data[..n].chunks_exact(24) {
                                let kind = u16::from_ne_bytes([event[16], event[17]]);
                                let code = u16::from_ne_bytes([event[18], event[19]]);
                                let value = i32::from_ne_bytes(event[20..24].try_into().unwrap());
                                match kind {
                                    1 if value == 0 => {
                                        pad.held.remove(&code);
                                    }
                                    1 => {
                                        pad.held.insert(code);
                                    }
                                    3 if (code as usize) < pad.values.len() => {
                                        pad.values[code as usize] = value
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Err(e) => return e.kind() == std::io::ErrorKind::WouldBlock,
                    }
                }
            });
        }

        fn json(&self) -> String {
            self.open
                .values()
                .enumerate()
                .map(|(id, (_, pad))| pad.json(id))
                .collect::<Vec<_>>()
                .join(",")
        }
    }

    fn connect_x() -> Outcome<RustConnection> {
        let (conn, screen) = RustConnection::connect(None)?;
        let root = conn.setup().roots[screen].root;
        conn.xinput_xi_query_version(2, 2)?.reply()?;
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: xinput::Device::ALL_MASTER.into(),
                mask: vec![
                    XIEventMask::RAW_KEY_PRESS
                        | XIEventMask::RAW_KEY_RELEASE
                        | XIEventMask::RAW_BUTTON_PRESS
                        | XIEventMask::RAW_BUTTON_RELEASE
                        | XIEventMask::RAW_MOTION,
                ],
            }],
        )?
        .check()?;
        conn.flush()?;
        Ok(conn)
    }

    fn held_keys(conn: &RustConnection) -> Outcome<BTreeSet<u32>> {
        let map = conn.query_keymap()?.reply()?.keys;
        Ok((8..256u32)
            .filter(|c| map[*c as usize / 8] & 1 << (c % 8) != 0)
            .filter_map(virtual_key)
            .collect())
    }

    #[derive(Default)]
    struct Mouse {
        buttons: BTreeSet<u32>,
        dx: f64,
        dy: f64,
        wheel: i32,
    }

    /// Core button numbers to the left, right, middle, back, forward order.
    fn mouse_button(detail: u32) -> Option<u32> {
        Some(match detail {
            1 => 0,
            3 => 1,
            2 => 2,
            8 => 3,
            9 => 4,
            _ => return None,
        })
    }

    fn motion(event: &xinput::RawMotionEvent) -> (f64, f64) {
        let mut values = event.axisvalues_raw.iter();
        let (mut dx, mut dy) = (0.0, 0.0);
        for axis in 0..event.valuator_mask.len() * 32 {
            if event.valuator_mask[axis / 32] & 1 << (axis % 32) == 0 {
                continue;
            }
            let Some(value) = values.next() else { break };
            let value = value.integral as f64 + value.frac as f64 / 4294967296.0;
            match axis {
                0 => dx = value,
                1 => dy = value,
                _ => {}
            }
        }
        (dx, dy)
    }

    pub fn run() -> Outcome<()> {
        let args: Vec<String> = std::env::args().collect();
        let hotkeys = match args.get(1).map(String::as_str) {
            Some("inputs") => false,
            Some("hotkeys") => true,
            _ => return Err("uso: ClipperInput inputs|hotkeys <pid> [teclas]".into()),
        };
        let parent: i32 = args.get(2).ok_or("falta el proceso principal")?.parse()?;
        let wanted: BTreeSet<u32> = args[3..].iter().filter_map(|k| k.parse().ok()).collect();
        unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
        if unsafe { libc::getppid() } != parent {
            return Ok(());
        }

        let conn = match connect_x() {
            Ok(conn) => Some(conn),
            Err(error) if hotkeys => return Err(error),
            // Without an X server controllers can still be recorded.
            Err(error) => {
                eprintln!("Teclado y mouse no disponibles: {error}");
                None
            }
        };
        let mut keys = match &conn {
            Some(conn) => held_keys(conn).unwrap_or_default(),
            None => BTreeSet::new(),
        };
        let mut mouse = Mouse::default();
        let mut pads = Pads {
            open: BTreeMap::new(),
            ignored: BTreeSet::new(),
            scanned: None,
        };
        emit(if hotkeys { "ready" } else { "{\"ready\":true}" });
        let mut last = String::new();
        let mut last_emit = Instant::now() - RESCAN;
        let mut last_sync = Instant::now();

        loop {
            let mut fds = Vec::new();
            if let Some(conn) = &conn {
                fds.push(conn.stream().as_raw_fd());
            }
            if !hotkeys {
                pads.scan();
                fds.extend(pads.open.values().map(|(file, _)| file.as_raw_fd()));
            }
            let mut poll: Vec<_> = fds
                .into_iter()
                .map(|fd| libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                })
                .collect();
            unsafe { libc::poll(poll.as_mut_ptr(), poll.len() as _, 500) };

            if let Some(conn) = &conn {
                while let Some(event) = conn.poll_for_event()? {
                    match event {
                        Event::XinputRawKeyPress(e) => {
                            let Some(key) = virtual_key(e.detail) else { continue };
                            let pressed = keys.insert(key);
                            if hotkeys
                                && pressed
                                && wanted.contains(&key)
                                && !keys.iter().any(|k| is_modifier(*k))
                            {
                                emit(&format!("{key} {}", now_ms()));
                            }
                        }
                        Event::XinputRawKeyRelease(e) => {
                            if let Some(key) = virtual_key(e.detail) {
                                keys.remove(&key);
                            }
                        }
                        Event::XinputRawButtonPress(e) => match e.detail {
                            4 => mouse.wheel += 120,
                            5 => mouse.wheel -= 120,
                            n => mouse.buttons.extend(mouse_button(n)),
                        },
                        Event::XinputRawButtonRelease(e) => {
                            if let Some(button) = mouse_button(e.detail) {
                                mouse.buttons.remove(&button);
                            }
                        }
                        Event::XinputRawMotion(e) => {
                            let (dx, dy) = motion(&e);
                            mouse.dx += dx;
                            mouse.dy += dy;
                        }
                        _ => {}
                    }
                }
                // XWayland stops reporting when a native Wayland window takes
                // the focus, so a release can be missed. The keymap settles it.
                if last_sync.elapsed() >= Duration::from_secs(1) {
                    last_sync = Instant::now();
                    if !keys.is_empty() {
                        let held = held_keys(conn)?;
                        keys.retain(|k| held.contains(k));
                    }
                }
            }
            if hotkeys {
                continue;
            }

            pads.read();
            let state = format!(
                "{{\"keys\":{:?},\"mouse\":{{\"buttons\":{:?},\"dx\":{},\"dy\":{},\"wheel\":{}}},\"pads\":[{}]}}",
                keys.iter().collect::<Vec<_>>(),
                mouse.buttons.iter().collect::<Vec<_>>(),
                mouse.dx.round() as i64,
                mouse.dy.round() as i64,
                mouse.wheel,
                pads.json()
            );
            if state != last || last_emit.elapsed() >= Duration::from_secs(1) {
                emit(&format!("{{\"t\":{},\"state\":{state}}}", now_ms()));
                last = state;
                last_emit = Instant::now();
            }
            mouse.dx = 0.0;
            mouse.dy = 0.0;
            mouse.wheel = 0;
            // Same 8 ms cadence as Windows; a 1000 Hz mouse must not flood the pipe.
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{keys::virtual_key, pad::*};

    #[test]
    fn keycodes_match_the_recorded_windows_keys() {
        for (evdev, key) in [
            (1, 27), (2, 49), (11, 48), (16, 81), (17, 87), (30, 65), (50, 77), (57, 32),
            (59, 112), (66, 119), (68, 121), (87, 122), (88, 123), (71, 103), (75, 100),
            (79, 97), (82, 96), (96, 269), (97, 163), (100, 165), (183, 124), (194, 135),
        ] {
            assert_eq!(virtual_key(evdev + 8), Some(key), "evdev {evdev}");
        }
        assert_eq!(virtual_key(3), None);
        assert_eq!(virtual_key(8 + 240), None);
    }

    fn pad(vendor: u16, product: u16) -> Pad {
        let mut pad = Pad { vendor, product, ..Pad::default() };
        for axis in [0, 1, 3, 4] {
            pad.ranges[axis] = Range { min: -32768, max: 32767, present: true };
        }
        for axis in [2, 5] {
            pad.ranges[axis] = Range { min: 0, max: 1023, present: true };
        }
        pad
    }

    #[test]
    fn xbox_controls_use_xinput_bits_and_directions() {
        let mut xbox = pad(0x045e, 0x028e);
        xbox.held.extend([304, 307, 310, 315]);
        xbox.values[1] = -32768;
        xbox.values[3] = 32767;
        xbox.values[5] = 1023;
        xbox.values[17] = -1;
        assert_eq!(xbox.buttons(), 4096 | 16384 | 256 | 16 | 1);
        let json = xbox.json(0);
        assert!(json.contains("\"id\":0,\"buttons\""));
        assert!(json.contains("\"lt\":0,\"rt\":255,\"lx\":0,\"ly\":1,\"rx\":1,\"ry\":0"), "{json}");
    }

    #[test]
    fn playstation_faces_are_positional() {
        let mut ps5 = pad(SONY, 0x0ce6);
        ps5.held.extend([307, 316]);
        assert_eq!(ps5.buttons(), 32768);
        let json = ps5.json(1);
        assert!(json.contains("\"id\":17,\"kind\":\"dualsense\"") && json.contains("\"guide\":true"));
        ps5.held = [308].into();
        assert_eq!(ps5.buttons(), 16384);
    }
}

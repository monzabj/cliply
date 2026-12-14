use super::*;
use std::{
    collections::{HashMap, VecDeque},
    io::{Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, Ordering::*},
        Mutex,
    },
};
use wasapi::*;
type Batch = VecDeque<(i64, Arc<Vec<u8>>)>;
#[derive(Default)]
struct Tracks {
    streams: HashMap<String, Batch>,
    bytes: usize,
    continuous: Option<(PathBuf, i64, HashMap<String, fs::File>)>,
}
#[derive(Clone, Default)]
pub struct Audio {
    tracks: Arc<Mutex<Tracks>>,
    halt: Arc<AtomicBool>,
}
fn name(pid: u32) -> String {
    use windows::{
        core::PWSTR,
        Win32::{Foundation::CloseHandle, System::Threading::*},
    };
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut b = [0u16; 2048];
            let mut n = 2048;
            let r = QueryFullProcessImageNameW(
                p,
                PROCESS_NAME_FORMAT(0),
                PWSTR(b.as_mut_ptr()),
                &mut n,
            );
            let _ = CloseHandle(p);
            if r.is_ok() {
                return Path::new(&String::from_utf16_lossy(&b[..n as usize]))
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
            }
        }
    }
    format!("Proceso {pid}")
}
fn record(
    a: &Audio,
    key: &str,
    pid: Option<u32>,
    retention: i64,
    enabled: &AtomicBool,
    mic: &str,
) -> Result<()> {
    let mut client = if let Some(p) = pid {
        AudioClient::new_application_loopback_client(p, true)?
    } else {
        let devices = DeviceEnumerator::new()?;
        let dir = if key == "mic" {
            Direction::Capture
        } else {
            Direction::Render
        };
        let device = if key == "mic" && !mic.is_empty() {
            devices.get_device(mic)?
        } else {
            devices.get_default_device(dir)?
        };
        device.get_iaudioclient()?
    };
    let format = WaveFormat::new(16, 16, SampleType::Int, 48000, 2, None);
    client.initialize_client(
        &format,
        Direction::Capture,
        StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        },
        None,
    )?;
    let event = client.set_get_eventhandle()?;
    let reader = client.get_audiocaptureclient()?;
    client.start_stream()?;
    let mut buf = vec![0; 192000];
    let mut clock = 0;
    while !a.halt.load(Relaxed) && enabled.load(Relaxed) {
        if event.wait_for_event(300).is_err() {
            continue;
        }
        while reader.get_next_packet_size()?.unwrap_or_default() > 0 {
            let (frames, _) = reader.read_from_device(&mut buf)?;
            if frames == 0 {
                break;
            }
            let data = &buf[..frames as usize * 4];
            let end = now() * 48;
            if (clock + frames as i64 - end).abs() > 2400 {
                clock = end - frames as i64;
            }
            let start = clock;
            clock += frames as i64;
            if data.iter().all(|s| *s == 0) {
                continue;
            }
            let mut t = a.tracks.lock().unwrap();
            if let Some((dir, zero, files)) = &mut t.continuous {
                let offset = (start - *zero * 48).max(0) * 4;
                if !files.contains_key(key) {
                    files.insert(
                        key.to_owned(),
                        fs::File::create(dir.join(format!("{key}.pcm")))?,
                    );
                }
                let f = files.get_mut(key).unwrap();
                f.seek(SeekFrom::Start(offset as u64))?;
                f.write_all(data)?;
            }
            t.streams
                .entry(key.to_owned())
                .or_default()
                .push_back((start, Arc::new(data.to_vec())));
            t.bytes += data.len();
            if t.bytes > 192 * 1024 * 1024 || t.streams[key].len().is_multiple_of(100) {
                let mut bytes = 0;
                for q in t.streams.values_mut() {
                    while q.front().is_some_and(|(x, _)| *x < end - retention * 48000) {
                        bytes += q.pop_front().unwrap().1.len()
                    }
                }
                t.bytes -= bytes;
                while t.bytes > 192 * 1024 * 1024 {
                    if let Some(q) = t
                        .streams
                        .values_mut()
                        .filter(|q| !q.is_empty())
                        .min_by_key(|q| q[0].0)
                    {
                        t.bytes -= q.pop_front().unwrap().1.len()
                    } else {
                        break;
                    }
                }
            }
        }
    }
    client.stop_stream()?;
    Ok(())
}
pub fn microphones() -> Vec<(String, String)> {
    let _ = initialize_mta();
    let Ok(devices) =
        DeviceEnumerator::new().and_then(|e| e.get_device_collection(Direction::Capture))
    else {
        return vec![];
    };
    (&devices)
        .into_iter()
        .filter_map(|d| {
            let d = d.ok()?;
            Some((d.get_id().ok()?, d.get_friendlyname().ok()?))
        })
        .collect()
}
fn active() -> Result<Vec<u32>> {
    let dev = DeviceEnumerator::new()?.get_default_device(Direction::Render)?;
    let ss = dev
        .get_iaudiosessionmanager()?
        .get_audiosessionenumerator()?;
    let mut ids = vec![];
    for s in &ss {
        let Ok(s) = s else { continue };
        if s.get_state().ok() == Some(SessionState::Active) {
            let p = s.get_process_id().unwrap_or_default();
            if p != 0 && p != std::process::id() && !ids.contains(&p) {
                ids.push(p)
            }
        }
    }
    Ok(ids)
}
impl Audio {
    pub fn start(c: J, seconds: i64, events: Sender<String>) -> Self {
        let a = Self::default();
        let audio = a.clone();
        thread::spawn(move || {
            let _ = initialize_mta();
            let mut running = HashMap::<String, Arc<AtomicBool>>::new();
            while !audio.halt.load(Relaxed) {
                let mut desired = vec![];
                if c["captureMic"] == true {
                    desired.push(("mic".into(), None))
                }
                if c["captureSystemAudio"] == true {
                    desired.push(("system".into(), None));
                    if c["captureAppAudio"] == true {
                        for pid in active().unwrap_or_default() {
                            desired.push((format!("app-{pid}"), Some(pid)))
                        }
                    }
                }
                running.retain(|k, v| {
                    if !desired.iter().any(|(x, _)| x == k) {
                        v.store(false, Relaxed)
                    }
                    v.load(Relaxed)
                });
                for (key, pid) in desired {
                    if running.contains_key(&key) {
                        continue;
                    }
                    let flag = Arc::new(AtomicBool::new(true));
                    running.insert(key.clone(), flag.clone());
                    let a = audio.clone();
                    let mic = txt(&c, "rustMic").to_owned();
                    let tx = events.clone();
                    thread::spawn(move || {
                        let _ = initialize_mta();
                        let mut warned = false;
                        while !a.halt.load(Relaxed) && flag.load(Relaxed) {
                            if let Err(e) = record(&a, &key, pid, seconds + 6, &flag, &mic) {
                                if !warned {
                                    let _ = tx.send(format!("Audio {key} · {e}"));
                                    warned = true
                                }
                                thread::sleep(Duration::from_secs(3))
                            }
                        }
                    });
                }
                thread::sleep(Duration::from_secs(1))
            }
        });
        a
    }
    pub fn stop(&self) {
        self.halt.store(true, Relaxed)
    }
    pub fn continuous(&self, p: Option<&Path>) {
        self.tracks.lock().unwrap().continuous = p.map(|dir| (dir.into(), now(), HashMap::new()))
    }
    pub fn extract(&self, dir: &Path, start: f64, duration: f64) -> Result<()> {
        let mut tracks = self.tracks.lock().unwrap().streams.clone();
        for (key, q) in tracks.iter_mut() {
            let mut out = None;
            for (pos, data) in q {
                let off = *pos - (start * 48.).round() as i64;
                let skip = (-off).max(0) as usize * 4;
                if skip >= data.len() || off >= (duration * 48000.) as i64 {
                    continue;
                }
                if out.is_none() {
                    out = Some(fs::File::create(dir.join(format!("{key}.pcm")))?)
                }
                let f = out.as_mut().unwrap();
                f.seek(SeekFrom::Start(off.max(0) as u64 * 4))?;
                f.write_all(&data[skip..])?;
            }
        }
        Ok(())
    }
}
pub fn layer(cmd: &mut Command, p: &Path) {
    cmd.args(["-f", "s16le", "-ar", "48000", "-ac", "2", "-i"])
        .arg(p);
}
pub fn save(dir: &Path, dst: &Path, dur: f64, row: &mut J) -> Result<()> {
    let mut apps = vec![];
    let mut bytes = 0;
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.extension().is_none_or(|x| x != "pcm") {
            continue;
        }
        let key = p.file_stem().unwrap().to_string_lossy();
        if key == "system" {
            continue;
        }
        let out = dst.with_extension(format!("{key}.m4a"));
        ensure!(!out.exists(), "La pista ya existe");
        let mut cmd = ff();
        layer(&mut cmd, &p);
        ff_run(
            cmd.args([
                "-af",
                "apad",
                "-t",
                &dur.to_string(),
                "-c:a",
                "aac",
                "-b:a",
                "160k",
            ])
            .arg(&out),
        )?;
        bytes += out.metadata()?.len();
        let file = out.file_name().unwrap().to_string_lossy();
        if key == "mic" {
            row["micFile"] = json!(file)
        } else {
            let label = name(key.trim_start_matches("app-").parse().unwrap_or_default());
            apps.push(json!({"file":file,"name":label,"exe":label,"id":key}));
        }
    }
    row["audioApps"] = json!(apps);
    row["audioBytes"] = json!(bytes);
    Ok(())
}

fn original(shot: bool) -> &'static [u8] {
    if shot {
        include_bytes!("../../public/shutter.wav")
    } else {
        include_bytes!("../../public/clip-cue.wav")
    }
}
#[derive(Clone)]
pub struct Cue {
    shot: bool,
    level: f32,
    custom: Arc<std::sync::OnceLock<Vec<i16>>>,
}
fn decode_file(path: PathBuf) -> Option<Vec<i16>> {
    let out = ff()
        .arg("-i")
        .arg(path)
        .args([
            "-vn", "-t", "5", "-ar", "48000", "-ac", "2", "-f", "s16le", "pipe:1",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    Some(
        out.stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|x| i16::from_le_bytes(*x))
            .collect(),
    )
}
impl Cue {
    pub fn configured(c: &J, shot: bool) -> Option<Self> {
        if c[if shot { "screenshotSound" } else { "soundCue" }] == false {
            return None;
        }
        let result = Self::prepare(c, shot, false);
        (result.level > 0.).then_some(result)
    }
    fn prepare(c: &J, shot: bool, test: bool) -> Self {
        let level = c["soundCueVolume"].as_f64().unwrap_or(0.5).clamp(0., 1.) as f32;
        let name = txt(
            c,
            if shot {
                "screenshotSoundFile"
            } else {
                "clipSoundFile"
            },
        );
        let file = if safe(name) {
            profile().join("sounds").join(name)
        } else {
            PathBuf::from(name)
        };
        let cue = Self {
            shot,
            level,
            custom: Arc::default(),
        };
        if file.is_absolute() {
            let ready = cue.clone();
            thread::spawn(move || {
                if file.is_file() {
                    if let Some(samples) = decode_file(file) {
                        let _ = ready.custom.set(samples);
                    }
                }
                if test {
                    ready.play()
                }
            });
        } else if test {
            cue.play()
        }
        cue
    }
    pub fn play(&self) {
        let sound = self.clone();
        thread::spawn(move || {
            let Ok((_stream, handle)) = rodio::OutputStream::try_default() else {
                return;
            };
            let Ok(sink) = rodio::Sink::try_new(&handle) else {
                return;
            };
            sink.set_volume(sound.level);
            if let Some(data) = sound.custom.get() {
                sink.append(rodio::buffer::SamplesBuffer::new(2, 48000, data.clone()));
            } else if let Ok(wav) =
                rodio::Decoder::new_wav(std::io::Cursor::new(original(sound.shot)))
            {
                sink.append(wav);
            }
            sink.sleep_until_end();
        });
    }
}
pub fn cue(c: &J, shot: bool) {
    Cue::prepare(c, shot, true);
}
#[test]
fn original_cues_and_settings() {
    assert_ne!(original(true), original(false));
    for shot in [false, true] {
        let wav = rodio::Decoder::new_wav(std::io::Cursor::new(original(shot))).unwrap();
        assert!(wav.count() > 1000);
        assert!(
            Cue::configured(&json!({"soundCue":false,"screenshotSound":false}), shot).is_none()
        );
        assert!(Cue::configured(&json!({"soundCueVolume":0}), shot).is_none());
        assert!(Cue::configured(&json!({}), shot).is_some());
    }
}

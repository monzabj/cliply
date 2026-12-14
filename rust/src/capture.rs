use super::*;
use std::{
    io::{BufRead, BufReader},
    process::Child,
    sync::atomic::{AtomicI64, Ordering::*},
};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::*,
    },
};
pub fn screens() -> Vec<J> {
    desktop::monitors().iter().map(|m|json!({"type":"screen","width":m.width,"height":m.height,"x":m.x,"y":m.y,"label":m.label,"name":format!("{} · {}×{}",m.label,m.width,m.height),"devicePath":m.device_path,"id":format!("screen:{}:{}",m.x,m.y),"idx":m.output_idx})).collect()
}
unsafe extern "system" fn collect(w: HWND, p: LPARAM) -> BOOL {
    if IsWindowVisible(w).as_bool() {
        let mut text = [0u16; 512];
        let n = GetWindowTextW(w, &mut text);
        if n > 0 {
            let name = String::from_utf16_lossy(&text[..n as usize]);
            if name != "Program Manager" && !name.starts_with("Clipper") {
                (*(p.0 as *mut Vec<J>)).push(
                    json!({"type":"window","name":name,"id":format!("window:{}:0",w.0 as usize)}),
                )
            }
        }
    }
    BOOL(1)
}
pub fn windows() -> Vec<J> {
    let mut sources = vec![];
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut sources as *mut _ as isize));
    }
    sources
}
pub fn matches(s: &J, other: &J) -> bool {
    if s["type"] != other["type"] {
        return false;
    }
    if s["type"] == "window" {
        return s["name"] == other["name"];
    }
    if !txt(s, "devicePath").is_empty() {
        return txt(s, "devicePath").eq_ignore_ascii_case(txt(other, "devicePath"));
    }
    s["width"].is_number() && s["width"] == other["width"] && s["height"] == other["height"]
}
pub fn resolve(s: &J) -> Result<J> {
    let list = if s["type"] == "screen" {
        screens()
    } else {
        windows()
    };
    let mut found = list.into_iter().filter(|i| matches(s, i));
    let live = found.next().context("Esperando la fuente")?;
    ensure!(found.next().is_none(), "Hay dos fuentes iguales");
    Ok(live)
}
fn source(cmd: &mut Command, s: &J, fps: u64, gpu: bool) {
    if s["type"] == "window" {
        cmd.args([
            "-f",
            "gdigrab",
            "-framerate",
            &fps.to_string(),
            "-i",
            &format!("title={}", txt(s, "name")),
        ]);
    } else if gpu {
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            &format!(
                "ddagrab=output_idx={}:framerate={fps}:draw_mouse=1",
                s["idx"]
            ),
        ]);
    } else {
        cmd.args([
            "-f",
            "gdigrab",
            "-framerate",
            &fps.to_string(),
            "-offset_x",
            &s["x"].to_string(),
            "-offset_y",
            &s["y"].to_string(),
            "-video_size",
            &format!("{}x{}", s["width"], s["height"]),
            "-i",
            "desktop",
        ]);
    }
}
#[cfg(test)]
#[test]
fn vp9_buffer_and_recording() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let d = temp.path();
    let mut cmd = ff();
    cmd.args([
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=30:duration=7",
        "-c:v",
        "libvpx-vp9",
        "-deadline",
        "realtime",
        "-cpu-used",
        "8",
        "-lag-in-frames",
        "0",
        "-threads",
        "3",
        "-g",
        "15",
        "-force_key_frames",
        "expr:gte(t,n_forced*0.5)",
        "-f",
        "segment",
        "-segment_time",
        "2",
        "-segment_format",
        "ivf",
        "-segment_wrap",
        "3",
        "-segment_list_size",
        "3",
        "-segment_list",
    ])
    .arg(d.join("list.csv"))
    .args(["-segment_list_type", "csv", "-reset_timestamps", "0"])
    .arg(d.join("seg%03d.ivf"));
    ff_run(&mut cmd)?;
    let p = d.join("video.ivf");
    let cut = ring::Cut {
        directory: d.into(),
        destination: p.clone(),
        wrap: 3,
        offset: 10.,
        end: 6.8,
        duration: 3.2,
    }
    .stream()?;
    assert!((cut.start_wall - 3510.).abs() < 0.01);
    assert!((cut.dur - 3.3).abs() < 0.04);
    let row = finish(d, d, &p, "Sample", &J::Null, 0., cut.dur, None)?;
    let clip = file(d, &row, "fileName")?;
    assert_eq!(row["format"], "webm");
    assert!((probe(&clip)?.0 - cut.dur).abs() < 0.1);
    ff_run(
        ff().args(["-xerror", "-i"])
            .arg(&clip)
            .args(["-f", "null", "-"]),
    )?;
    let long = finish(d, d, &clip, "Long", &J::Null, 0., cut.dur, Some(vec![]))?;
    assert!(file(d, &long, "markerFile")?.is_file());
    Ok(())
}
pub fn preview(s: &J) -> Option<egui::ColorImage> {
    let mut cmd = ff();
    source(&mut cmd, s, 10, false);
    let mut child = cmd
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let read = thread::spawn(move || {
        let mut pixels = vec![0; 320 * 180 * 3];
        pipe.read_exact(&mut pixels).ok()?;
        Some(egui::ColorImage::from_rgb([320, 180], &pixels))
    });
    let start = Instant::now();
    while matches!(child.try_wait(), Ok(None)) && start.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(30))
    }
    let _ = child.kill();
    let _ = child.wait();
    read.join().ok()?
}
pub fn shot(base: PathBuf, src: J, copy: bool, only: bool) -> Result<()> {
    let s = resolve(&src)?;
    let d = base.join("Capturas");
    fs::create_dir_all(&d)?;
    let mut cmd = ff();
    source(&mut cmd, &s, 10, false);
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("shot.png");
    ff_run(cmd.args(["-frames:v", "1"]).arg(&p))?;
    if copy || only {
        let image = image::open(&p)?.into_rgba8();
        arboard::Clipboard::new()?.set_image(arboard::ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: image.as_raw().as_slice().into(),
        })?;
    }
    if !only {
        let out = unique(
            &d,
            &chrono::Local::now()
                .format("Captura %d-%m-%Y %H-%M-%S")
                .to_string(),
            "png",
        );
        copy_new(&p, &out)?;
        let mut row = media(&out, 0., &s)?;
        let _ = thumb(&base, &mut row);
        commit(&base, &row, false)?;
    }
    Ok(())
}
pub struct Feed {
    child: Child,
    dir: Arc<tempfile::TempDir>,
    time: Arc<AtomicI64>,
    last: Arc<AtomicI64>,
    offset: Arc<AtomicI64>,
    wrap: u32,
    pub encoder: String,
    pub source: J,
    pub started: i64,
}
impl Drop for Feed {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
impl Feed {
    pub fn spawn(s: &J, c: &J, len: u64, attempt: usize, continuous: bool) -> Result<Self> {
        let live = resolve(s)?;
        let dir = Arc::new(tempfile::Builder::new().prefix("clipper-rust-").tempdir()?);
        let fps = c["fps"].as_u64().unwrap_or(60).clamp(10, 120);
        let b = format!(
            "{}M",
            c["videoBitrateMbps"].as_u64().unwrap_or(12).clamp(1, 120)
        );
        let wrap = (len.div_ceil(2) + 5) as u32;
        let mut cmd = ff();
        cmd.args(["-nostats", "-progress", "pipe:1", "-stats_period", "0.25"]);
        let gpu = live["idx"].is_number() && attempt < 4;
        source(&mut cmd, &live, fps, gpu);
        let vp9 = c["codec"] == "vp9";
        let encoder = if vp9 {
            "libvpx-vp9"
        } else {
            match attempt {
                0 => "h264_nvenc",
                1 => "h264_amf",
                2 => "h264_qsv",
                _ => "libx264",
            }
        };
        if !gpu {
            cmd.args(["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p"]);
        } else if vp9 || attempt == 3 {
            cmd.args(["-vf", "hwdownload,format=bgra,format=yuv420p"]);
        } else if attempt == 2 {
            cmd.args(["-vf", "hwmap=derive_device=qsv,format=qsv"]);
        }
        cmd.args(["-c:v", encoder]);
        if vp9 {
            cmd.args([
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-row-mt",
                "1",
                "-threads",
                "4",
                "-lag-in-frames",
                "0",
            ]);
        } else {
            match attempt {
                0 => {
                    cmd.args([
                        "-preset",
                        "p4",
                        "-tune",
                        "hq",
                        "-rc",
                        "cbr",
                        "-no-scenecut",
                        "1",
                    ]);
                }
                1 => {}
                2 => {}
                _ => {
                    cmd.args([
                        "-preset",
                        "veryfast",
                        "-tune",
                        "zerolatency",
                        "-threads",
                        "4",
                    ]);
                }
            }
        }
        cmd.args([
            "-b:v",
            &b,
            "-maxrate",
            &b,
            "-bufsize",
            &b,
            "-bf",
            "0",
            "-g",
            &(fps / 2).to_string(),
            "-force_key_frames",
            "expr:gte(t,n_forced*0.5)",
            "-flush_packets",
            "1",
        ]);
        if continuous {
            cmd.arg(
                dir.path()
                    .join(if vp9 { "video.webm" } else { "video.mkv" }),
            );
        } else {
            cmd.args([
                "-f",
                "segment",
                "-segment_time",
                "2",
                "-segment_format",
                if vp9 { "ivf" } else { "mpegts" },
                "-segment_wrap",
                &wrap.to_string(),
                "-segment_list",
            ])
            .arg(dir.path().join("list.csv"))
            .args([
                "-segment_list_type",
                "csv",
                "-segment_list_size",
                &wrap.to_string(),
                "-reset_timestamps",
                "0",
            ])
            .arg(
                dir.path()
                    .join(if vp9 { "seg%03d.ivf" } else { "seg%03d.ts" }),
            );
        }
        let mut child = cmd
            .stdout(Stdio::piped())
            .stdin(Stdio::piped())
            .stderr(fs::File::create(dir.path().join("log"))?)
            .spawn()?;
        let stdout = child.stdout.take().unwrap();
        let time = Arc::new(AtomicI64::new(0));
        let last = Arc::new(AtomicI64::new(now()));
        let offset = Arc::new(AtomicI64::new(i64::MAX));
        let (t, l, o) = (time.clone(), last.clone(), offset.clone());
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(value) = line
                    .strip_prefix("out_time_us=")
                    .and_then(|s| s.parse::<i64>().ok())
                {
                    let ms = value / 1000;
                    if ms > t.load(Relaxed) {
                        let at = now();
                        o.fetch_min(at - ms, Relaxed);
                        l.store(at, Relaxed);
                        t.store(ms, Release);
                    }
                }
            }
        });
        Ok(Self {
            child,
            dir,
            time,
            last,
            offset,
            wrap,
            encoder: encoder.into(),
            source: live,
            started: now(),
        })
    }
    pub fn seconds(&self) -> f64 {
        self.time.load(Acquire) as f64 / 1000.
    }
    pub fn dead(&mut self) -> bool {
        now() - self.last.load(Relaxed) > 7000 || self.child.try_wait().ok().flatten().is_some()
    }
    pub fn clip(
        &self,
        len: f64,
        base: PathBuf,
        a: audio::Audio,
        track: inputs::History,
        tx: Sender<String>,
    ) -> Result<()> {
        ensure!(self.seconds() > 0.25, "El búfer se está llenando");
        let when = now();
        let (dir, wrap, time, origin) = (
            self.dir.clone(),
            self.wrap,
            self.time.clone(),
            self.offset.clone(),
        );
        let mut src = self.source.clone();
        let vp9 = self.encoder == "libvpx-vp9";
        let game = game();
        src["app"] = json!(game);
        job(tx, move || {
            let tmp = tempfile::tempdir()?;
            let p = tmp.path().join(if vp9 { "video.ivf" } else { "video.ts" });
            for _ in 0..20 {
                if origin.load(Relaxed) + time.load(Acquire) >= when {
                    break;
                }
                thread::sleep(Duration::from_millis(40));
            }
            let offset = origin.load(Relaxed);
            let cut = ring::Cut {
                directory: dir.path().into(),
                destination: p.clone(),
                wrap,
                offset: offset as f64,
                end: ((when - offset).min(time.load(Acquire))) as f64 / 1000.,
                duration: len,
            }
            .stream()?;
            a.extract(tmp.path(), cut.start_wall, cut.dur)?;
            let name = format!(
                "{game} {} {}",
                chrono::Local::now().format("%d-%m-%Y %H-%M-%S-%3f"),
                txt(&src, "name")
            );
            let mut row = finish(&base, &base, &p, &name, &src, cut.v_rel, cut.dur, None)?;
            track.save(&base, &mut row, cut.start_wall as i64, cut.dur)?;
            commit(&base, &row, false)?;
            Ok(format!("Clip guardado · {:.1} s", cut.dur))
        });
        Ok(())
    }
    pub fn begin_audio(&self, a: &audio::Audio) {
        a.continuous(Some(self.dir.path()))
    }
    pub fn stop(
        mut self,
        base: PathBuf,
        dir: PathBuf,
        name: String,
        markers: Vec<J>,
    ) -> Result<String> {
        if let Some(mut pipe) = self.child.stdin.take() {
            let _ = pipe.write_all(b"q\n");
        }
        for _ in 0..100 {
            if self.child.try_wait()?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let p = self.dir.path().join(if self.encoder == "libvpx-vp9" {
            "video.webm"
        } else {
            "video.mkv"
        });
        let result = probe(&p)
            .and_then(|(duration, _, _)| {
                finish(
                    &base,
                    &dir,
                    &p,
                    &name,
                    &self.source,
                    0.,
                    duration,
                    Some(markers),
                )
            })
            .and_then(|r| commit(&base, &r, false));
        if let Err(e) = result {
            let pending = profile().join(format!("pendiente-{}", self.started));
            fs::create_dir_all(&pending)?;
            for entry in fs::read_dir(self.dir.path())? {
                let file = entry?;
                fs::copy(file.path(), pending.join(file.file_name()))?;
            }
            bail!("{e} · Temporal en {}", pending.display())
        }
        Ok("Grabación guardada".into())
    }
}
pub fn game() -> String {
    desktop::foreground(0)
        .and_then(|s| s.split_once(':').map(|(_, n)| n.to_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Clip".into())
}
#[allow(clippy::too_many_arguments)]
fn finish(
    base: &Path,
    d: &Path,
    p: &Path,
    name: &str,
    source: &J,
    seek: f64,
    dur: f64,
    markers: Option<Vec<J>>,
) -> Result<J> {
    fs::create_dir_all(d)?;
    let dir = p.parent().unwrap();
    let webm = p.extension().is_some_and(|e| e == "ivf" || e == "webm");
    let ext = if webm { "webm" } else { "mp4" };
    let dst = unique(d, name, ext);
    let mut cmd = ff();
    cmd.arg("-ss").arg(seek.to_string()).arg("-i").arg(p);
    let sys = dir.join("system.pcm");
    if sys.exists() {
        audio::layer(&mut cmd, &sys);
        cmd.args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-af",
            "apad",
            "-c:a",
            if webm { "libopus" } else { "aac" },
            "-b:a",
            "192k",
        ]);
    }
    if !webm {
        cmd.args(["-movflags", "+faststart"]);
    }
    let mut tmp = tempfile::Builder::new()
        .suffix(&format!(".{ext}"))
        .tempfile_in(d)?;
    ff_run(
        cmd.args(["-t", &dur.to_string(), "-c:v", "copy"])
            .arg(tmp.path()),
    )?;
    tmp.as_file_mut().sync_all()?;
    tmp.persist_noclobber(&dst)?;
    let mut r = media(&dst, dur, source)?;
    if let Some(m) = markers {
        r["recording"] = json!(true);
        r["storageDir"] = json!(d);
        r["markers"] = json!(m);
        let f = dst.with_extension("highlights.json");
        atomic(&f, &json!({"markers":m,"durationSec":dur,"version":1}))?;
        r["markerFile"] = json!(f.file_name().unwrap().to_string_lossy());
    }
    if let Err(e) = audio::save(dir, &dst, dur, &mut r) {
        r["audioWarning"] = json!(e.to_string());
    }
    let _ = thumb(base, &mut r);
    Ok(r)
}
pub struct Session {
    pub config: J,
    pub feed: Option<Feed>,
    pub wanted: bool,
    pub length: u64,
    pub attempt: usize,
    next: i64,
    checked: i64,
}
impl Session {
    pub fn new(s: &J, c: &J) -> Self {
        let length = items(&c["hotkeys"])
            .iter()
            .filter(|k| {
                k["action"] == "clip" && (k["sessionId"].is_null() || k["sessionId"] == s["id"])
            })
            .filter_map(|k| k["durationSec"].as_u64())
            .max()
            .unwrap_or(30)
            .clamp(1, 300);
        Self {
            config: s.clone(),
            feed: None,
            wanted: s["autoArm"] == true && s["source"].is_object(),
            length,
            attempt: 0,
            next: 0,
            checked: 0,
        }
    }
    pub fn tick(&mut self, c: &J) {
        if !self.wanted {
            self.feed = None;
            return;
        }
        if let Some(f) = self.feed.as_mut() {
            let mut changed = false;
            if now() - self.checked > 5000 {
                self.checked = now();
                changed = resolve(&self.config["source"]).ok().as_ref() != Some(&f.source);
            }
            if !changed && !f.dead() {
                return;
            }
            if f.seconds() < 1. {
                self.attempt = (self.attempt + 1) % 5;
            }
            self.feed = None;
            self.next = now() + 400;
        }
        if self.feed.is_none() && now() >= self.next {
            match Feed::spawn(&self.config["source"], c, self.length, self.attempt, false) {
                Ok(f) => self.feed = Some(f),
                Err(_) => self.next = now() + 3500,
            }
        }
    }
}

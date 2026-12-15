use super::*;
use inputs::Map;
use std::sync::atomic::{AtomicBool, Ordering::*};
fn level(v: &J, field: &str, mute: &str) -> f64 {
    if v[mute] == true {
        0.
    } else {
        v[field].as_f64().unwrap_or(1.).clamp(0., 1.5)
    }
}
fn layers(base: &Path, r: &J, src: &Path) -> Result<Vec<(PathBuf, f64)>> {
    let m = &r["mix"];
    let game = level(m, "game", "gameMuted");
    let mut channels = vec![];
    let apps = items(&r["audioApps"]);
    if apps
        .iter()
        .any(|a| level(&m["apps"][txt(a, "id")], "volume", "muted") != 1.)
    {
        for a in apps {
            let path = txt(a, "file");
            ensure!(safe(path), "Pista inválida");
            channels.push((
                folder(base, r).join(path),
                game * level(&m["apps"][txt(a, "id")], "volume", "muted"),
            ));
        }
    } else {
        channels.push((src.to_owned(), game))
    }
    if r["micFile"].is_string() {
        channels.push((file(base, r, "micFile")?, level(m, "mic", "micMuted")))
    }
    Ok(channels)
}
fn mix(cmd: &mut Command, layers: &[(PathBuf, f64)], seek: f64, first: usize) -> Result<String> {
    let mut filter = String::new();
    let mut labels = String::new();
    let mut count = 0;
    for (p, gain) in layers {
        if *gain <= 0. {
            continue;
        }
        let info = ff().args(["-loglevel", "info", "-i"]).arg(p).output()?;
        if !String::from_utf8_lossy(&info.stderr).contains("Audio:") {
            continue;
        }
        cmd.args(["-ss", &seek.to_string(), "-i"]).arg(p);
        filter += &format!("[{}:a:0]volume={gain}[a{count}];", first + count);
        labels += &format!("[a{count}]");
        count += 1;
    }
    Ok(if count == 0 {
        String::new()
    } else {
        format!("{filter}{labels}amix=inputs={count}:normalize=0:dropout_transition=0[audio]")
    })
}
fn listen(
    layers: Vec<(PathBuf, f64)>,
    start: f64,
    stop: Arc<AtomicBool>,
    begin: Instant,
    speed: f64,
) -> Result<()> {
    let mut cmd = ff();
    let filter = mix(&mut cmd, &layers, start, 0)?;
    if filter.is_empty() {
        return Ok(());
    }
    let (_stream, handle) = rodio::OutputStream::try_default()?;
    let sink = rodio::Sink::try_new(&handle)?;
    let mut child = cmd
        .args([
            "-filter_complex",
            &format!("{filter};[audio]atempo={speed}[out]"),
            "-map",
            "[out]",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut data = [0; 3840];
    let mut pipe = child.stdout.take().unwrap();
    let mut skip = None;
    while !stop.load(Relaxed) && pipe.read_exact(&mut data).is_ok() {
        let n = skip.get_or_insert_with(|| begin.elapsed().as_millis() / 20);
        if *n > 0 {
            *n -= 1;
            continue;
        }
        while sink.len() > 6 && !stop.load(Relaxed) {
            thread::sleep(Duration::from_millis(10))
        }
        sink.append(rodio::buffer::SamplesBuffer::new(
            2,
            48000,
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|x| i16::from_le_bytes(*x))
                .collect::<Vec<_>>(),
        ));
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}
pub struct Player {
    pub apps_open: bool,
    pub confirm_delete: bool,
    strip: Option<Receiver<egui::ColorImage>>,
    film: Option<egui::TextureHandle>,
    audio_pending: bool,
    last_draw: Instant,
    direct: Option<direct::Direct>,
    pub renamed: bool,
    pub row: J,
    base: PathBuf,
    src: PathBuf,
    video: Option<Arc<Vec<u8>>>,
    future: Option<(f64, Vec<u8>)>,
    aspect: f32,
    overlay: Option<egui::TextureHandle>,
    frames: Option<Receiver<(f64, Vec<u8>)>>,
    stop: Arc<AtomicBool>,
    start: Instant,
    from: f64,
    pub dur: f64,
    pub pos: f64,
    pub playing: bool,
    pub full: bool,
    size: [usize; 2],
    pub left: f64,
    pub right: f64,
    pub speed: f64,
    pub map: Map,
    pub controllers: Vec<u64>,
    last: usize,
    pub count: u64,
    pub dropped: u64,
    pub saving: Arc<AtomicBool>,
    pub volume: f64,
    pub shot: bool,
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed)
    }
}
impl Player {
    pub fn open(base: &Path, r: J) -> Result<Self> {
        let shot = r["kind"] == "shot";
        let path = if r["savedEdit"].is_object() {
            original(base, &r)?
        } else {
            file(base, &r, "fileName")?
        };
        let (dur, w, h) = if shot {
            let (w, h) = image::image_dimensions(&path)?;
            (1., w, h)
        } else {
            probe(&path)?
        };
        let map = Map::new(base, &r);
        let scale = (1920. / w as f64).min(1080. / h as f64).min(1.);
        let even = |x: u32| ((x as f64 * scale * 0.5).round() as usize).max(1) * 2;
        let size = [even(w), even(h)];
        let left = r["savedEdit"]["start"]
            .as_f64()
            .unwrap_or(0.)
            .clamp(0., dur);
        let right = r["savedEdit"]["end"]
            .as_f64()
            .unwrap_or(dur)
            .clamp(left, dur);
        let mut p = Self {
            renamed: false,
            strip: None,
            apps_open: false,
            confirm_delete: false,
            film: None,
            audio_pending: false,
            last_draw: Instant::now(),
            direct: if map.show {
                None
            } else {
                Self::open_direct(&path, shot)
            },
            row: r,
            base: base.into(),
            src: path,
            dur,
            pos: left,
            from: left,
            video: None,
            future: None,
            aspect: w as f32 / h as f32,
            overlay: None,
            frames: None,
            stop: Arc::default(),
            start: Instant::now(),
            playing: false,
            full: false,
            size,
            left,
            right,
            speed: 1.,
            controllers: map.controllers(),
            map,
            last: usize::MAX,
            count: 0,
            dropped: 0,
            saving: Arc::default(),
            volume: 1.,
            shot,
        };
        p.seek(left, !shot);
        Ok(p)
    }
    fn open_direct(path: &Path, shot: bool) -> Option<direct::Direct> {
        if !(std::env::var_os("CLIPPER_TEST_SCREEN").is_some()
            && std::env::var_os("CLIPPER_TEST_DATA").is_some())
            && !shot
            && path.extension().is_some_and(|e| e == "mp4")
        {
            ui::parent().and_then(|w| direct::Direct::open(path, w).ok())
        } else {
            None
        }
    }
    pub fn toggle_map(&mut self) {
        self.map.show = !self.map.show;
        if !self.map.show {
            self.direct = Self::open_direct(&self.src, self.shot);
            self.frames = None;
            self.video = None;
            self.overlay = None;
            self.last = usize::MAX;
        }
        self.seek(self.pos, self.playing);
    }
    pub fn seek(&mut self, time: f64, play: bool) {
        self.stop.store(true, Relaxed);
        self.stop = Arc::default();
        self.playing = play;
        self.from = time.clamp(0., (self.dur - 0.04).max(0.));
        self.pos = self.from;
        self.future = None;
        self.start = Instant::now();
        self.audio_pending = false;
        if self.map.show {
            self.direct = None
        }
        if let Some(d) = &mut self.direct {
            let mix = self.row["micFile"].is_string()
                || level(&self.row["mix"], "game", "gameMuted") != 1.
                || items(&self.row["audioApps"]).iter().any(|a| {
                    level(&self.row["mix"]["apps"][txt(a, "id")], "volume", "muted") != 1.
                });
            self.audio_pending = mix && play;
            d.seek(
                self.pos,
                self.playing,
                self.speed,
                if mix { 0. } else { self.volume },
            );
            return;
        }
        let (tx, rx) = bounded(3);
        self.frames = Some(rx);
        let stop = self.stop.clone();
        let src = self.src.clone();
        let [w, h] = self.size;
        let offset = self.from;
        let shot = self.shot;
        thread::spawn(move || {
            if !shot && video::decode(&src, offset, [w, h], play, &stop, &tx).is_ok() {
                return;
            }
            if stop.load(Relaxed) {
                return;
            }
            let mut cmd = ff();
            if !shot {
                cmd.args(["-hwaccel", "auto"]);
            }
            cmd.args(["-threads","3","-ss",&offset.to_string(),"-i"]).arg(src)
 .args(["-an","-filter_threads","2","-vf",&format!("fps=60,scale={w}:{h}:flags=fast_bilinear:out_color_matrix=bt709:out_range=tv"),"-pix_fmt","nv12","-f","rawvideo","pipe:1"]);
            let Ok(mut child) = cmd.stdout(Stdio::piped()).spawn() else {
                return;
            };
            let mut pipe = child.stdout.take().unwrap();
            for i in 0u64.. {
                if stop.load(Relaxed) {
                    break;
                }
                let mut buf = vec![0; w * h * 3 / 2];
                if pipe.read_exact(&mut buf).is_err()
                    || tx.send((offset + i as f64 / 60., buf)).is_err()
                    || !play
                {
                    break;
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        if play {
            self.listen(offset)
        }
    }
    fn listen(&self, offset: f64) {
        let speed = self.speed;
        {
            let begin = Instant::now();
            let stop = self.stop.clone();
            if let Ok(mut layers) = layers(&self.base, &self.row, &self.src) {
                for (_, v) in &mut layers {
                    *v *= self.volume
                }
                thread::spawn(move || {
                    let _ = listen(layers, offset, stop, begin, speed);
                });
            }
        }
    }
    pub fn update(&mut self, ctx: &egui::Context) {
        if self.playing {
            self.pos = self.from + self.start.elapsed().as_secs_f64() * self.speed;
            if self.pos >= self.right {
                self.seek(self.left, true);
                return;
            }
        }
        let mut data = None;
        if let Some(rx) = &self.frames {
            while let Some((t, p)) = self.future.take().or_else(|| rx.try_recv().ok()) {
                if self.playing && t > self.pos + 0.004 {
                    self.future = Some((t, p));
                    break;
                }
                if data.is_some() {
                    self.dropped += 1;
                }
                data = Some(p);
            }
        }
        if let Some(bytes) = data {
            self.count += 1;
            self.video = Some(Arc::new(bytes));
        }
        if self.playing || self.video.is_none() {
            ctx.request_repaint_after(Duration::from_millis(8))
        }
    }
    pub fn needs_paint(&self) -> bool {
        self.direct.is_none() || self.last_draw.elapsed() >= Duration::from_millis(280)
    }
    pub fn draw(&mut self, ui: &mut egui::Ui, area: egui::Rect, gpu: &Arc<video::Pipeline>) {
        let sz = egui::vec2(self.aspect, 1.);
        let sz = sz * (area.width() / sz.x).min(area.height() / sz.y);
        let rect = egui::Rect::from_center_size(area.center(), sz);
        if let Some(d) = &mut self.direct {
            self.last_draw = Instant::now();
            if self.playing {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(
                    (self.right - self.pos).clamp(0.016, 0.28),
                ));
            }
            match d.present(rect, ui.ctx().pixels_per_point()) {
                Ok(Some((pos, count, dropped))) => {
                    if self.audio_pending && pos >= self.from - 0.05 && pos <= self.from + 0.8 {
                        self.audio_pending = false;
                        self.listen(pos)
                    }
                    self.count = count;
                    self.dropped = dropped;
                    self.pos = pos;
                    if self.playing && self.pos >= self.right - 0.01 {
                        self.seek(self.left, true)
                    }
                    return;
                }
                Ok(None) => return,
                Err(_) => {
                    self.direct = None;
                    self.seek(self.pos, self.playing)
                }
            }
        }
        self.update(ui.ctx());
        let Some(video) = &self.video else {
            ui.spinner();
            return;
        };
        gpu.draw(ui, rect, self.size, video.clone());
        if !self.map.show {
            return;
        }
        let idx = self.map.index(self.pos);
        if self.last != idx {
            let im = self.map.raster(idx);
            self.overlay = Some(ui.ctx().load_texture(
                "input",
                egui::ColorImage::from_rgba_unmultiplied([520, 252], im.as_raw()),
                Default::default(),
            ));
            self.last = idx;
        }
        let (x, y, w, h) = geometry(&self.map, sz.x as f64, sz.y as f64);
        let overlay = egui::Rect::from_min_size(
            rect.min + egui::vec2(x as f32, y as f32),
            egui::vec2(w as f32, h as f32),
        );
        let response = ui.put(
            overlay,
            egui::Image::new(self.overlay.as_ref().unwrap())
                .fit_to_exact_size(overlay.size())
                .sense(egui::Sense::drag()),
        );
        if response.dragged() {
            let d = response.drag_delta();
            self.map.prefs["preset"] = json!("free");
            self.map.prefs["x"] =
                json!(((x as f32 + d.x) / (sz.x - w as f32).max(1.)).clamp(0., 1.));
            self.map.prefs["y"] =
                json!(((y as f32 + d.y) / (sz.y - h as f32).max(1.)).clamp(0., 1.));
        }
    }
    pub fn strip(&mut self, ui: &mut egui::Ui) -> Option<f64> {
        if self.strip.is_none() && self.film.is_none() {
            let path = self.src.clone();
            let duration = self.dur;
            let (tx, rx) = bounded(1);
            self.strip = Some(rx);
            thread::spawn(move || {
                let mut cmd = ff();
                cmd.args(["-threads", "2"]);
                if duration > 10. {
                    cmd.args(["-skip_frame", "nokey"]);
                }
                let filter=format!("fps=12/{:.4}:round=up,scale=128:72:force_original_aspect_ratio=decrease,pad=128:72:(ow-iw)/2:(oh-ih)/2,tpad=stop_mode=clone:stop=12,tile=12x1",duration.max(0.1));
                if let Ok(out) = cmd
                    .arg("-i")
                    .arg(path)
                    .args([
                        "-an",
                        "-filter_threads",
                        "1",
                        "-vf",
                        &filter,
                        "-frames:v",
                        "1",
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "pipe:1",
                    ])
                    .output()
                {
                    if out.stdout.len() == 1536 * 72 * 3 {
                        let _ = tx.send(egui::ColorImage::from_rgb([1536, 72], &out.stdout));
                    }
                }
            });
        }
        if let Some(im) = self.strip.as_ref().and_then(|r| r.try_recv().ok()) {
            self.film = Some(ui.ctx().load_texture("timeline", im, Default::default()));
            self.strip = None;
        }
        let (ruler, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 13.), egui::Sense::hover());
        let ticks = (ruler.width() / 180.).floor().max(2.) as usize;
        for i in 0..ticks {
            let sec = self.dur * i as f64 / ticks as f64;
            ui.painter().text(
                egui::pos2(
                    ruler.left() + ruler.width() * i as f32 / ticks as f32,
                    ruler.center().y,
                ),
                egui::Align2::LEFT_CENTER,
                format!("{}:{:02}", sec as u64 / 60, sec as u64 % 60),
                egui::FontId::monospace(10.),
                C::GRAY,
            );
        }
        let (rect, res) = ui.allocate_exact_size(
            egui::vec2(
                ui.available_width(),
                (ui.available_width() / 21.33).clamp(22., 54.),
            ),
            egui::Sense::click_and_drag(),
        );
        let rect = rect.shrink2(egui::vec2(9., 2.));
        if let Some(tex) = &self.film {
            ui.painter().image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                C::WHITE,
            );
        }
        let x = |t: f64| rect.left() + rect.width() * (t / self.dur.max(0.001)) as f32;
        for (a, b) in [(rect.left(), x(self.left)), (x(self.right), rect.right())] {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(egui::pos2(a, rect.top()), egui::pos2(b, rect.bottom())),
                0.,
                C::from_black_alpha(175),
            );
        }
        ui.painter()
            .vline(x(self.pos), rect.y_range(), (2., C::GOLD));
        let mut seek = None;
        let selected = egui::Rect::from_min_max(
            egui::pos2(x(self.left), rect.top()),
            egui::pos2(x(self.right), rect.bottom()),
        );
        ui.painter()
            .rect_stroke(selected, 4., (2., C::WHITE), egui::StrokeKind::Inside);
        for (i, edge) in [(0, selected.left() - 5.), (1, selected.right() + 5.)] {
            let handle = egui::Rect::from_center_size(
                egui::pos2(edge, rect.center().y),
                egui::vec2(14., rect.height() + 5.),
            );
            let hit = ui
                .interact(handle, ui.id().with(("cut", i)), egui::Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            ui.painter()
                .rect_filled(handle, 4., if hit.dragged() { C::GOLD } else { C::WHITE });
            for dx in [-1.5, 1.5] {
                ui.painter().vline(
                    edge + dx,
                    rect.center().y - 7.0..=rect.center().y + 7.,
                    (1., C::GRAY),
                );
            }
            if hit.dragged() || hit.drag_stopped() {
                if let Some(mouse) = hit.interact_pointer_pos() {
                    let time =
                        ((mouse.x - rect.left()) / rect.width()).clamp(0., 1.) as f64 * self.dur;
                    if i == 0 {
                        self.left = time.min((self.right - 0.1).max(0.));
                    } else {
                        self.right = time.max((self.left + 0.1).min(self.dur));
                    }
                    if hit.drag_stopped() {
                        seek = Some(if i == 0 {
                            self.left
                        } else {
                            (self.right - 0.08).max(self.left)
                        })
                    }
                }
            }
        }
        if seek.is_some() {
            return seek;
        }
        res.interact_pointer_pos()
            .filter(|_| res.clicked() || res.drag_stopped())
            .map(|p| ((p.x - rect.left()) / rect.width()).clamp(0., 1.) as f64 * self.dur)
    }
    pub fn invalidate(&mut self) {
        self.last = usize::MAX;
    }
    pub fn save(&mut self, mode: &str, tx: Sender<String>) {
        if self.saving.swap(true, Relaxed) {
            return;
        }
        self.stop.store(true, Relaxed);
        self.playing = false;
        self.frames = None;
        self.direct = None;
        let busy = self.saving.clone();
        self.row["displayName"] = self.row["title"].clone();
        let (r, base, map, left, right, mode) = (
            self.row.clone(),
            self.base.clone(),
            self.map.clone(),
            self.left,
            self.right,
            mode.to_owned(),
        );
        job(tx, move || {
            let res = edit(&base, r, map, left, right, &mode);
            busy.store(false, Relaxed);
            res
        })
    }
}
fn geometry(map: &Map, w: f64, h: f64) -> (f64, f64, f64, f64) {
    let scale =
        (w * map.prefs["scale"].as_f64().unwrap_or(40.).clamp(10., 100.) / 52000.).min(h / 252.);
    let x = (w - scale * 520.) * map.prefs["x"].as_f64().unwrap_or(0.).clamp(0., 1.);
    let y = (h - scale * 252.) * map.prefs["y"].as_f64().unwrap_or(1.).clamp(0., 1.);
    (x, y, 520. * scale, 252. * scale)
}
pub fn edit(base: &Path, mut row: J, map: Map, start: f64, end: f64, mode: &str) -> Result<String> {
    let current = file(base, &row, "fileName")?;
    let orig = original(base, &row)?;
    let edited = row["savedEdit"].is_object();
    let src = if edited {
        orig.clone()
    } else {
        current.clone()
    };
    let dir = folder(base, &row);
    ensure!(safe(txt(&row, "id")), "Identificador inválido");
    let _guard = edit_lock(&dir, &row)?;
    let (duration, w, h) = probe(&src)?;
    let dur = end.min(duration) - start;
    let ext = current.extension().unwrap_or_default().to_string_lossy();
    let tmp = tempfile::Builder::new()
        .suffix(&format!(".{ext}"))
        .tempfile_in(&dir)?;
    if mode == "restore" {
        ensure!(edited, "El clip ya es original");
        fs::copy(&orig, tmp.path())?;
        row["savedEdit"] = J::Null;
        row["durationSec"] = json!(duration);
        row["mix"] = json!({"mic":1,"game":1});
    } else {
        ensure!(dur > 0.05, "Recorte demasiado corto");
        let mut cmd = ff();
        cmd.args(["-ss", &start.to_string(), "-i"]).arg(&src);
        let mut filters = String::new();
        if map.show {
            cmd.args([
                "-f", "rawvideo", "-pix_fmt", "rgba", "-s", "520x252", "-r", "30", "-i", "pipe:0",
            ])
            .stdin(Stdio::piped());
            let (x, y, w, h) = geometry(&map, w as f64, h as f64);
            filters = format!(
                "[1:v]scale={}:{}[map];[0:v][map]overlay={}:{}[v]",
                w.round(),
                h.round(),
                x.round(),
                y.round()
            );
        }
        let audio = mix(
            &mut cmd,
            &layers(base, &row, &src)?,
            start,
            if map.show { 2 } else { 1 },
        )?;
        if !audio.is_empty() {
            if !filters.is_empty() {
                filters.push(';')
            }
            filters += &audio
        }
        if !filters.is_empty() {
            cmd.args(["-filter_complex", &filters]);
        }
        cmd.args(["-map", if map.show { "[v]" } else { "0:v:0" }]);
        if !audio.is_empty() {
            cmd.args([
                "-map",
                "[audio]",
                "-c:a",
                if ext == "webm" { "libopus" } else { "aac" },
            ]);
        }
        if ext == "webm" {
            cmd.args(["-c:v", "libvpx-vp9", "-deadline", "realtime"]);
        } else {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "18",
                "-movflags",
                "+faststart",
            ]);
        }
        let mut child = cmd
            .args(["-threads", "4", "-t", &dur.to_string()])
            .arg(tmp.path())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut pipe) = child.stdin.take() {
            let m = map.clone();
            thread::spawn(move || {
                let mut prev = usize::MAX;
                let mut data = vec![];
                for frame in 0..(dur * 30.).ceil() as u64 {
                    let idx = m.index(start + frame as f64 / 30.);
                    if idx != prev {
                        data = m.raster(idx).into_raw();
                        prev = idx
                    }
                    if pipe.write_all(&data).is_err() {
                        break;
                    }
                }
            });
        }
        let out = child.wait_with_output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        probe(tmp.path())?;
        if mode == "new" {
            let dest = unique(&dir, "Recorte", &ext);
            tmp.persist_noclobber(&dest)?;
            let mut new = media(&dest, dur, &row["source"])?;
            new["storageDir"] = json!(dir);
            let _ = thumb(base, &mut new);
            commit(base, &new, false)?;
            return Ok("Recorte nuevo guardado".into());
        }
        if !edited {
            copy_new(&current, &orig)?;
        }
        row["savedEdit"] = json!({"originalSize":src.metadata()?.len(),"originalDuration":duration,"start":start,"end":end,"prefs":if map.show{map.prefs}else{J::Null}});
        row["durationSec"] = json!(dur);
    }
    row["sizeBytes"] = json!(tmp.path().metadata()?.len());
    row["mediaRevision"] = json!(now().to_string());
    let rollback = tempfile::tempdir_in(&dir)?;
    let backup = rollback.path().join("old");
    fs::hard_link(&current, &backup).or_else(|_| fs::copy(&current, &backup).map(|_| ()))?;
    let result = tmp.persist(&current);
    if result.is_err() && !edited {
        let _ = fs::remove_file(&orig);
    }
    result?;
    if let Err(e) = commit(base, &row, false) {
        if fs::rename(&backup, &current).is_err() {
            let _ = rollback.keep();
        } else if !edited {
            let _ = fs::remove_file(&orig);
        }
        return Err(e);
    }
    if mode == "restore" {
        let _ = fs::remove_file(orig);
    }
    let _ = thumb(base, &mut row);
    commit(base, &row, false)?;
    Ok("Guardado en el archivo del clip".into())
}
fn edit_lock(dir: &Path, r: &J) -> Result<fs::File> {
    let sub = dir.join(".originals");
    fs::create_dir_all(&sub)?;
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sub.join(format!("{}.lock", txt(r, "id"))))?;
    f.try_lock()?;
    Ok(f)
}

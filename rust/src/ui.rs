use super::*;
use capture::{Feed, Session};
use egui::{vec2, Button, RichText, Ui};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use player::Player;
use std::collections::{HashMap, HashSet};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    TrayIcon, TrayIconBuilder,
};
const GOLD: C = C::from_rgb(255, 184, 38);
const MINT: C = C::from_rgb(126, 237, 184);
const SURF: C = C::from_rgb(30, 32, 38);
fn action(ui: &mut Ui, t: &str) -> bool {
    ui.add(
        Button::new(RichText::new(t).strong().color(C::BLACK))
            .fill(GOLD)
            .min_size(vec2(0., 30.)),
    )
    .clicked()
}
fn clock(s: f64) -> String {
    format!("{}:{:02}", s as u64 / 60, s as u64 % 60)
}
fn field(ui: &mut Ui, label: &str, value: &mut J) {
    let mut text = value.as_str().unwrap_or_default().to_owned();
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.text_edit_singleline(&mut text).changed() {
            *value = json!(text)
        }
    });
}
fn check(ui: &mut Ui, label: &str, v: &mut J) {
    let mut val = v == true;
    if ui.checkbox(&mut val, label).changed() {
        *v = json!(val)
    }
}
fn select(ui: &mut Ui, id: &str, value: &mut J, choices: &[(&str, &str)]) {
    let label = choices
        .iter()
        .find(|(k, _)| *k == txtv(value))
        .map(|(_, s)| *s)
        .unwrap_or("Elegir");
    egui::ComboBox::from_id_salt(id)
        .width(90.)
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (k, v) in choices {
                ui.selectable_value(value, json!(k), *v);
            }
        });
}
fn txtv(v: &J) -> &str {
    v.as_str().unwrap_or("")
}
fn folder_button(ui: &mut Ui, val: &mut J) {
    if ui.button("Elegir carpeta").clicked() {
        if let Some(d) = rfd::FileDialog::new().pick_folder() {
            *val = json!(d)
        }
    }
}
struct Long {
    feed: Feed,
    name: String,
    dir: PathBuf,
    markers: Vec<J>,
}
pub struct App {
    updater: update::State,
    gpu: Arc<video::Pipeline>,
    cfg: J,
    base: PathBuf,
    tab: usize,
    rows: Vec<J>,
    loading: Option<Receiver<Result<Vec<J>>>>,
    error: Option<String>,
    rx: Receiver<String>,
    tx: Sender<String>,
    query: String,
    filter: usize,
    selected: HashSet<String>,
    thumbs: HashMap<String, egui::TextureHandle>,
    requests: HashSet<String>,
    images: Sender<(String, PathBuf)>,
    loaded: Receiver<(String, Option<egui::ColorImage>)>,
    note: String,
    until: i64,
    player: Option<Player>,
    session: Vec<Session>,
    audio: Option<audio::Audio>,
    input: Option<inputs::History>,
    manager: GlobalHotKeyManager,
    keys: Vec<(HotKey, J)>,
    failures: Vec<String>,
    _tray: TrayIcon,
    quit: bool,
    hidden: bool,
    choices: Vec<J>,
    long: Option<Long>,
    dialog: bool,
    mics: Vec<(String, String)>,
    at: i64,
    last: i64,
    bench: bool,
    stage: String,
    paints: u64,
}
impl App {
    pub fn new(cc: &eframe::CreationContext, c: J, icon: egui::IconData) -> Result<Self> {
        let ctx = &cc.egui_ctx;
        let mut v = egui::Visuals::dark();
        v.panel_fill = C::from_rgb(16, 17, 21);
        v.window_fill = SURF;
        v.widgets.inactive.bg_fill = SURF;
        v.widgets.inactive.weak_bg_fill = SURF;
        v.selection.bg_fill = C::from_rgb(117, 81, 9);
        v.hyperlink_color = GOLD;
        v.override_text_color = Some(C::from_rgb(231, 233, 239));
        ctx.set_visuals(v);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = vec2(9., 8.);
            s.spacing.button_padding = vec2(10., 6.);
            s.animation_time = 0.14;
        });
        let menu = Menu::new();
        for (id, label) in [
            ("open", "Abrir Clipper"),
            ("save", "Guardar clip"),
            ("exit", "Salir"),
        ] {
            menu.append(&MenuItem::with_id(id, label, true, None))?;
        }
        let tray = TrayIconBuilder::new()
            .with_icon(tray_icon::Icon::from_rgba(
                icon.rgba,
                icon.width,
                icon.height,
            )?)
            .with_tooltip("Clipper Rust")
            .with_menu(Box::new(menu))
            .build()?;
        let (tx, rx) = unbounded();
        let manager = GlobalHotKeyManager::new()?;
        let (images, jobs) = unbounded::<(String, PathBuf)>();
        let (out, loaded) = bounded(12);
        let repaint = ctx.clone();
        thread::spawn(move || {
            for (id, p) in jobs {
                let img = image::open(p).ok().map(|im| {
                    let t = im.thumbnail(400, 225).into_rgba8();
                    egui::ColorImage::from_rgba_unmultiplied(
                        [t.width() as usize, t.height() as usize],
                        t.as_raw(),
                    )
                });
                if out.send((id, img)).is_err() {
                    break;
                }
                repaint.request_repaint();
            }
        });
        let bench = std::env::var_os("CLIPPER_TEST_DATA").is_some()
            && std::env::args().any(|a| a == "--bench");
        let base = root(&c);
        let sessions = items(&c["sessions"])
            .iter()
            .map(|s| Session::new(s, &c))
            .collect();
        let mut a = Self {
            updater: update::State::start(),
            gpu: Arc::new(unsafe { video::Pipeline::new(cc.gl.as_ref().context("OpenGL")?)? }),
            cfg: c,
            base,
            session: sessions,
            tab: 0,
            rows: vec![],
            loading: None,
            error: None,
            tx,
            rx,
            query: String::new(),
            filter: 0,
            selected: HashSet::new(),
            thumbs: HashMap::new(),
            requests: HashSet::new(),
            images,
            loaded,
            note: String::new(),
            until: 0,
            player: None,
            audio: None,
            input: None,
            manager,
            keys: vec![],
            failures: vec![],
            _tray: tray,
            quit: false,
            hidden: false,
            choices: vec![],
            long: None,
            dialog: false,
            mics: vec![],
            at: now(),
            last: 0,
            bench,
            stage: String::new(),
            paints: 0,
        };
        a.reload();
        a.register();
        a.refresh();
        if a.session.iter().all(|s| s.config["source"].is_null()) && !bench {
            a.tab = 1;
        }
        Ok(a)
    }
    fn refresh(&mut self) {
        self.choices = capture::screens();
        self.choices.extend(capture::windows());
    }
    fn notify(&mut self, s: impl Into<String>) {
        self.note = s.into();
        self.until = now() + 5500;
    }
    fn reload(&mut self) {
        let base = self.base.clone();
        let (tx, rx) = bounded(1);
        self.loading = Some(rx);
        self.error = None;
        thread::spawn(move || {
            let _ = tx.send(list(&base));
        });
    }
    fn register(&mut self) {
        for (k, _) in self.keys.drain(..) {
            let _ = self.manager.unregister(k);
        }
        self.failures.clear();
        let mut keys = items(&self.cfg["hotkeys"]).to_vec();
        for (k, act) in [
            ("continuousToggleKey", "toggle"),
            ("continuousMarkerKey", "mark"),
        ] {
            if !txt(&self.cfg, k).is_empty() {
                keys.push(json!({"action":act,"accelerator":self.cfg[k]}))
            }
        }
        for k in keys {
            let name = txt(&k, "accelerator").replace("CommandOrControl", "Ctrl");
            if let Ok(key) = name.parse::<HotKey>() {
                if self.manager.register(key).is_ok() {
                    self.keys.push((key, k));
                    continue;
                }
            }
            self.failures.push(name);
        }
    }
    fn apply(&mut self) -> Result<()> {
        ensure!(
            self.long.is_none(),
            "Terminá la grabación antes de cambiar la captura"
        );
        let dir = root(&self.cfg);
        ensure!(dir.is_absolute(), "Carpeta inválida");
        fs::create_dir_all(&dir)?;
        list(&dir)?;
        atomic(&profile().join("rust-settings.json"), &self.cfg)?;
        self.register();
        self.session = items(&self.cfg["sessions"])
            .iter()
            .map(|s| Session::new(s, &self.cfg))
            .collect();
        self.stop_helpers();
        self.base = dir;
        self.selected.clear();
        self.reload();
        self.notify("Ajustes guardados");
        Ok(())
    }
    fn stop_helpers(&mut self) {
        if let Some(a) = self.audio.take() {
            a.stop()
        }
        if let Some(i) = self.input.take() {
            i.stop()
        }
    }
    fn helpers(&mut self) {
        let live = self.session.iter().any(|s| s.wanted && s.feed.is_some());
        let secs = self.session.iter().map(|s| s.length).max().unwrap_or(30) as i64;
        if live || self.long.is_some() {
            if self.audio.is_none()
                && (self.cfg["captureSystemAudio"] == true || self.cfg["captureMic"] == true)
            {
                self.audio = Some(audio::Audio::start(self.cfg.clone(), secs, self.tx.clone()))
            }
            if live && self.input.is_none() && self.cfg["rustInputs"] == true {
                self.input = Some(inputs::History::start(secs))
            }
        } else {
            self.stop_helpers()
        }
    }
    fn quick(&mut self) {
        let k = items(&self.cfg["hotkeys"])
            .iter()
            .filter(|k| k["action"] == "clip")
            .max_by_key(|k| k["isDefault"] == true)
            .cloned()
            .unwrap_or(json!({"durationSec":30,"action":"clip"}));
        self.hotkey(&k)
    }
    fn hotkey(&mut self, k: &J) {
        match txt(k, "action") {
            "toggle" => {
                if self.long.is_some() {
                    self.finish()
                } else if self.cfg["continuousSource"].is_object() {
                    if let Err(e) = self.begin() {
                        self.notify(e.to_string())
                    }
                } else {
                    self.dialog = true
                }
                return;
            }
            "mark" => {
                self.mark();
                return;
            }
            _ => {}
        }
        let mut found = false;
        let mut error = None;
        for session in &mut self.session {
            let src = &session.config["source"];
            if src.is_null() {
                continue;
            }
            if k["pinned"] != false && k["target"].is_object() {
                if !capture::matches(&k["target"], src) {
                    continue;
                }
            } else if k["sessionId"].is_string() && session.config["id"] != k["sessionId"] {
                continue;
            }
            let base = self.base.clone();
            found = true;
            if k["action"] == "clip" {
                if let Some(feed) = &session.feed {
                    if let Err(e) = feed.clip(
                        k["durationSec"].as_f64().unwrap_or(30.),
                        base,
                        self.audio.clone().unwrap_or_default(),
                        self.input.clone().unwrap_or_default(),
                        self.tx.clone(),
                    ) {
                        error = Some(e.to_string())
                    }
                } else {
                    session.wanted = true;
                    error = Some("Se inició el búfer para los próximos clips".into())
                }
            } else {
                let (src, copy, only) = (
                    src.clone(),
                    self.cfg["screenshotCopy"] == true,
                    k["action"] == "shot-copy",
                );
                job(self.tx.clone(), move || {
                    capture::shot(base, src, copy, only)?;
                    Ok("Captura lista".into())
                });
            }
        }
        if !found {
            self.notify("Elegí una pantalla en Captura")
        } else if let Some(e) = error {
            self.notify(e)
        }
    }
    fn begin(&mut self) -> Result<()> {
        ensure!(self.long.is_none(), "Grabación activa");
        let s = &self.cfg["continuousSource"];
        let name = txt(&self.cfg, "continuousName").to_owned();
        ensure!(!name.is_empty(), "Falta el nombre");
        let d = PathBuf::from(txt(&self.cfg, "continuousDir"));
        ensure!(d.is_absolute(), "Elegí la carpeta");
        fs::create_dir_all(&d)?;
        let attempt = self
            .session
            .iter()
            .find(|item| capture::matches(&item.config["source"], s) && item.feed.is_some())
            .map_or(0, |v| v.attempt);
        let feed = Feed::spawn(s, &self.cfg, 30, attempt, true)?;
        self.long = Some(Long {
            feed,
            name,
            dir: d,
            markers: vec![],
        });
        self.helpers();
        if let Some(a) = &self.audio {
            self.long.as_ref().unwrap().feed.begin_audio(a)
        }
        self.dialog = false;
        atomic(&profile().join("rust-settings.json"), &self.cfg)?;
        Ok(())
    }
    fn mark(&mut self) {
        if let Some(l) = &mut self.long {
            let n = l.markers.len() + 1;
            l.markers.push(json!({"id":now().to_string(),"label":format!("Destacado {n}"),"timeSec":l.feed.seconds()}));
            self.notify("Destacado guardado")
        }
    }
    fn finish(&mut self) {
        if let Some(l) = self.long.take() {
            if let Some(a) = &self.audio {
                a.continuous(None)
            }
            let b = self.base.clone();
            job(self.tx.clone(), move || {
                l.feed.stop(b, l.dir, l.name, l.markers)
            });
            self.notify("Guardando grabación…")
        }
    }
    fn tick(&mut self, ctx: &egui::Context) {
        self.updater.poll();
        if self.bench {
            self.benchmark(ctx)
        }
        if now() - self.last > 300 {
            self.last = now();
            for s in &mut self.session {
                s.tick(&self.cfg)
            }
            self.helpers();
            if self.long.as_mut().is_some_and(|l| l.feed.dead()) {
                self.finish();
                self.notify("Se cortó la grabación. Recuperando archivo…")
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.loading = None;
            match result {
                Ok(rows) => self.rows = rows,
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        while let Ok((id, im)) = self.loaded.try_recv() {
            if let Some(im) = im {
                if self.thumbs.len() >= 96 {
                    self.thumbs.clear();
                    self.requests.clear()
                }
                self.thumbs
                    .insert(id, ctx.load_texture("thumbnail", im, Default::default()));
            }
        }
        while let Ok(s) = self.rx.try_recv() {
            if !self.bench
                && (s.starts_with("Clip guardado") && self.cfg["soundCue"] == true
                    || s == "Captura lista" && self.cfg["screenshotSound"] != false)
            {
                audio::cue(
                    self.cfg["soundCueVolume"].as_f64().unwrap_or(0.5) as f32,
                    s == "Captura lista",
                );
            }
            if !s.starts_with("Error") && !s.starts_with("Audio") {
                if s.starts_with("Guardado en") {
                    self.player = None;
                    self.thumbs.clear();
                    self.requests.clear();
                }
                self.reload();
            }
            self.notify(s);
        }
        while let Ok(e) = GlobalHotKeyEvent::receiver().try_recv() {
            if e.state == HotKeyState::Pressed {
                if let Some((_, key)) = self.keys.iter().find(|(k, _)| k.id() == e.id).cloned() {
                    self.hotkey(&key)
                }
            }
        }
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            match e.id.0.as_str() {
                "exit" => {
                    if pending() {
                        self.notify("Esperá a que termine el guardado")
                    } else if self.long.is_none() {
                        self.quit = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                    } else {
                        self.finish()
                    }
                }
                "save" => self.quick(),
                _ => {
                    self.hidden = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus)
                }
            }
        }
    }
    fn window(&mut self, ctx: &egui::Context) {
        if self.at > 0 {
            self.at = 0;
            if self.bench
                || self.cfg["startMinimized"] == true
                || std::env::args().any(|s| s == "--hidden")
            {
                self.hidden = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.player = None;
            self.hidden = true;
        }
        if !self.hidden {
            ctx.request_repaint_after(Duration::from_millis(if self.loading.is_some() {
                40
            } else {
                400
            }));
        }
    }
    fn gallery(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Biblioteca");
            ui.weak(format!("{}", self.rows.len()));
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Buscar juego o clip")
                    .desired_width(190.),
            );
            for (i, label) in ["Todo", "Clips", "Capturas", "Grabaciones"]
                .iter()
                .enumerate()
            {
                if ui.selectable_value(&mut self.filter, i, *label).changed() {
                    self.selected.clear()
                }
            }
            if ui.button("Importar Medal").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    let b = self.base.clone();
                    let tx = self.tx.clone();
                    self.notify("Copiando desde Medal…");
                    job(tx, move || {
                        Ok(format!("{} archivos importados", import(&b, &d)?))
                    });
                }
            }
            if ui.button("Abrir carpeta").clicked() {
                reveal(&self.base, false);
            }
        });
        if self.loading.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Cargando biblioteca…");
            });
            return;
        }
        if let Some(e) = &self.error {
            ui.colored_label(GOLD, e);
            if ui.button("Reintentar").clicked() {
                self.reload()
            }
            return;
        }
        if self.rows.is_empty() {
            ui.add_space(100.);
            ui.vertical_centered(|ui| {
                ui.heading("Tu primer clip");
                ui.label("Elegí una pantalla y configurá tu atajo de captura.");
                if action(ui, "Elegir pantalla") {
                    self.tab = 1
                }
            });
            return;
        }
        let query = self.query.to_lowercase();
        let rows: Vec<_> = self
            .rows
            .iter()
            .filter(|r| match self.filter {
                1 => r["kind"] != "shot" && r["recording"] != true,
                2 => r["kind"] == "shot",
                3 => r["recording"] == true,
                _ => true,
            })
            .filter(|r| {
                [
                    txt(r, "title"),
                    txt(r, "fileName"),
                    txt(&r["source"], "app"),
                ]
                .iter()
                .any(|v| v.to_lowercase().contains(&query))
            })
            .collect();
        self.selected
            .retain(|id| rows.iter().any(|r| txt(r, "id") == id));
        if !self.selected.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(GOLD, format!("{} seleccionados", self.selected.len()));
                if ui.button("Todos").clicked() {
                    self.selected
                        .extend(rows.iter().map(|r| txt(r, "id").to_owned()));
                }
                for (title, remove, copy) in [
                    ("Copiar a…", false, true),
                    ("Mover a…", true, true),
                    ("Papelera", true, false),
                ] {
                    if ui.button(title).clicked() {
                        let d = if copy {
                            rfd::FileDialog::new().pick_folder()
                        } else {
                            None
                        };
                        if copy && d.is_none() {
                            continue;
                        }
                        if remove
                            && !confirm(&format!("{title} · {} archivos", self.selected.len()))
                        {
                            continue;
                        }
                        let chosen: Vec<_> = rows
                            .iter()
                            .filter(|r| self.selected.contains(txt(r, "id")))
                            .map(|r| (*r).clone())
                            .collect();
                        let base = self.base.clone();
                        job(self.tx.clone(), move || {
                            for r in chosen {
                                transfer(&base, &r, d.as_deref(), remove)?
                            }
                            Ok("Operación terminada".into())
                        });
                        self.selected.clear();
                    }
                }
                if ui.button("Cancelar").clicked() {
                    self.selected.clear()
                }
            });
        }
        let cols = ((ui.available_width() / 247.) as usize).max(1);
        let width = (ui.available_width() - 12. * cols as f32) / cols as f32;
        let h = width * 0.5625 + 62.;
        egui::ScrollArea::vertical().show_rows(ui, h, rows.len().div_ceil(cols), |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for r in rows.iter().skip(row * cols).take(cols) {
                        let id = txt(r, "id").to_owned();
                        let selected = self.selected.contains(&id);
                        ui.allocate_ui_with_layout(
                            vec2(width, h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                let (rect, resp) = ui.allocate_exact_size(
                                    vec2(width, width * 0.5625),
                                    egui::Sense::click(),
                                );
                                let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
                                ui.painter().rect_filled(
                                    rect,
                                    9.,
                                    if selected {
                                        GOLD
                                    } else {
                                        SURF.gamma_multiply(1.0f32 + hover * 0.3)
                                    },
                                );
                                if let Some(tex) = self.thumbs.get(&id) {
                                    let sz = tex.size_vec2();
                                    let sz = sz * (rect.width() / sz.x).min(rect.height() / sz.y);
                                    ui.painter().image(
                                        tex.id(),
                                        egui::Rect::from_center_size(rect.center(), sz).shrink(2.),
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1., 1.),
                                        ),
                                        C::WHITE,
                                    );
                                } else if self.requests.insert(id.clone()) {
                                    let path = if r["kind"] == "shot" && !r["thumbnail"].is_string()
                                    {
                                        file(&self.base, r, "fileName").ok()
                                    } else if safe(txt(r, "thumbnail")) {
                                        Some(self.base.join(".thumbs").join(txt(r, "thumbnail")))
                                    } else {
                                        None
                                    };
                                    if let Some(p) = path {
                                        let _ = self.images.send((id.clone(), p));
                                    }
                                }
                                let badge = if r["kind"] == "shot" {
                                    "PNG".into()
                                } else {
                                    clock(r["durationSec"].as_f64().unwrap_or(0.))
                                };
                                let tag = egui::Rect::from_min_size(
                                    rect.max - vec2(65., 30.),
                                    vec2(58., 23.),
                                );
                                ui.painter().rect_filled(tag, 4., C::from_black_alpha(200));
                                ui.painter().text(
                                    tag.center(),
                                    egui::Align2::CENTER_CENTER,
                                    badge,
                                    egui::FontId::monospace(12.),
                                    C::WHITE,
                                );
                                let check = rect.right_top() + vec2(-19., 19.);
                                ui.painter().circle_filled(
                                    check,
                                    10.,
                                    if selected {
                                        GOLD
                                    } else {
                                        C::from_black_alpha(190)
                                    },
                                );
                                ui.painter().circle_stroke(
                                    check,
                                    10.,
                                    egui::Stroke::new(1.0_f32, C::WHITE),
                                );
                                if resp.clicked() {
                                    if !self.selected.is_empty()
                                        || resp
                                            .interact_pointer_pos()
                                            .is_some_and(|p| p.distance(check) < 18.)
                                    {
                                        if selected {
                                            self.selected.remove(&id);
                                        } else {
                                            self.selected.insert(id);
                                        }
                                    } else {
                                        match Player::open(&self.base, (*r).clone()) {
                                            Ok(p) => self.player = Some(p),
                                            Err(e) => {
                                                let _ = self.tx.send(format!("Error · {e}"));
                                            }
                                        }
                                    }
                                }
                                ui.add(
                                    egui::Label::new(RichText::new(txt(r, "title")).strong())
                                        .truncate(),
                                );
                                ui.weak(format!(
                                    "{}   ·   {:.1} MB",
                                    txt(r, "createdAt").get(..10).unwrap_or(""),
                                    r["sizeBytes"].as_f64().unwrap_or(0.) / 1e6
                                ));
                            },
                        );
                    }
                });
            }
        });
    }
    fn sources(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Captura");
            if ui.button("Actualizar fuentes").clicked() {
                self.refresh()
            }
            if action(ui, "Aplicar cambios") {
                if let Err(e) = self.apply() {
                    self.notify(e.to_string())
                }
            }
        });
        ui.label("Los atajos de cada pantalla quedan vinculados al dispositivo físico. Las ventanas cerradas se esperan en silencio.");
        egui::ScrollArea::vertical().show(ui, |ui| {
            for i in 0..self.session.len() {
                let s = &mut self.session[i];
                if !s.config["source"].is_object() {
                    continue;
                }
                let id = txt(&s.config, "id").to_owned();
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(txt(&s.config["source"], "name"));
                        let row = &mut self.cfg["sessions"][i];
                        check(ui, "Inicio automático", &mut row["autoArm"]);
                        if ui
                            .button(if s.wanted { "Parar" } else { "Iniciar" })
                            .clicked()
                        {
                            s.wanted = !s.wanted;
                        }
                        if let Some(f) = &s.feed {
                            ui.colored_label(
                                MINT,
                                format!(
                                    "{}   {} / {} s",
                                    f.encoder,
                                    f.seconds().min(s.length as f64) as u64,
                                    s.length
                                ),
                            );
                        } else if s.wanted {
                            ui.weak("Reconectando…");
                        }
                        if ui.button("Quitar").clicked() {
                            row["source"] = J::Null;
                            row["autoArm"] = json!(false);
                            s.wanted = false;
                            s.config["source"] = J::Null;
                            self.cfg["hotkeys"]
                                .as_array_mut()
                                .unwrap()
                                .retain(|k| k["sessionId"] != id)
                        }
                    });
                    let mut remove = None;
                    for (j, k) in self.cfg["hotkeys"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .enumerate()
                    {
                        if k["sessionId"] != id {
                            continue;
                        }
                        ui.push_id(j, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let mut acc = txt(k, "accelerator").to_owned();
                                if ui
                                    .add(egui::TextEdit::singleline(&mut acc).desired_width(150.))
                                    .changed()
                                {
                                    k["accelerator"] = json!(acc)
                                }
                                select(
                                    ui,
                                    "acción",
                                    &mut k["action"],
                                    &[
                                        ("clip", "Clip"),
                                        ("shot", "Captura"),
                                        ("shot-copy", "Solo copiar"),
                                    ],
                                );
                                if k["action"] == "clip" {
                                    let mut n = k["durationSec"].as_u64().unwrap_or(30);
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut n)
                                                .range(1..=300)
                                                .suffix(" s"),
                                        )
                                        .changed()
                                    {
                                        k["durationSec"] = json!(n)
                                    }
                                    check(ui, "Principal", &mut k["isDefault"]);
                                }
                                if ui.button("Quitar atajo").clicked() {
                                    remove = Some(j)
                                }
                            })
                        });
                    }
                    if let Some(j) = remove {
                        self.cfg["hotkeys"].as_array_mut().unwrap().remove(j);
                    }
                    if ui.button("+ Atajo").clicked() {
                        self.cfg["hotkeys"]
                            .as_array_mut()
                            .unwrap()
                            .push(key(&s.config, "F10"));
                    }
                });
            }
            ui.separator();
            ui.heading("Agregar pantalla o ventana");
            for source in &self.choices {
                if items(&self.cfg["sessions"])
                    .iter()
                    .any(|s| capture::matches(&s["source"], source))
                {
                    continue;
                }
                if ui.button(format!("+   {}", txt(source, "name"))).clicked() {
                    let id = format!("source-{}", now());
                    let config =
                        json!({"id":id,"source":source,"name":source["name"],"autoArm":true});
                    let hk = ["F8", "F9", "F10", "F11", "F6"]
                        .into_iter()
                        .find(|h| {
                            !items(&self.cfg["hotkeys"])
                                .iter()
                                .any(|k| txt(k, "accelerator") == *h)
                        })
                        .unwrap_or("Ctrl+F8");
                    self.cfg["hotkeys"]
                        .as_array_mut()
                        .unwrap()
                        .push(key(&config, hk));
                    self.cfg["sessions"]
                        .as_array_mut()
                        .unwrap()
                        .push(config.clone());
                    let mut s = Session::new(&config, &self.cfg);
                    s.wanted = false;
                    self.session.push(s);
                }
            }
        });
    }
    fn settings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Ajustes");
            if action(ui, "Guardar y aplicar") {
                if let Err(e) = self.apply() {
                    self.notify(e.to_string())
                }
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            let c = &mut self.cfg;
            ui.separator();
            ui.strong("Biblioteca");
            ui.horizontal(|ui| {
                ui.label(txt(c, "clipsDir"));
                folder_button(ui, &mut c["clipsDir"]);
            });
            ui.separator();
            ui.strong("Video y audio");
            ui.horizontal(|ui| {
                for fps in [30, 60] {
                    ui.selectable_value(&mut c["fps"], json!(fps), format!("{fps} FPS"));
                }
                let mut n = c["videoBitrateMbps"].as_u64().unwrap_or(12);
                if ui
                    .add(egui::Slider::new(&mut n, 2..=80).suffix(" Mbps"))
                    .changed()
                {
                    c["videoBitrateMbps"] = json!(n)
                }
            });
            check(ui, "Computadora", &mut c["captureSystemAudio"]);
            check(
                ui,
                "Separar aplicaciones con sonido",
                &mut c["captureAppAudio"],
            );
            check(ui, "Micrófono", &mut c["captureMic"]);
            egui::ComboBox::from_id_salt("mic")
                .selected_text(
                    self.mics
                        .iter()
                        .find(|(id, _)| c["rustMic"] == *id)
                        .map(|(_, name)| name.as_str())
                        .unwrap_or("Predeterminado"),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut c["rustMic"], json!(""), "Predeterminado");
                    for (id, n) in &self.mics {
                        ui.selectable_value(&mut c["rustMic"], json!(id), n);
                    }
                });
            ui.separator();
            ui.strong("Inputs opcionales");
            check(
                ui,
                "Guardar botones del control y teclas de juego en una pista editable",
                &mut c["rustInputs"],
            );
            ui.weak(concat!(
                "Mientras el búfer esté activo, se registran los botones del control y, ",
                "con una ventana de pantalla completa al frente, las teclas y botones del mouse. ",
                "El archivo .inputs.json queda junto al clip."
            ));
            check(ui, "Sonido al guardar clips", &mut c["soundCue"]);
            check(ui, "Sonido al guardar capturas", &mut c["screenshotSound"]);
            let mut level = c["soundCueVolume"].as_f64().unwrap_or(0.5);
            if ui
                .add(egui::Slider::new(&mut level, 0.0..=1.).text("Volumen de aviso"))
                .changed()
            {
                c["soundCueVolume"] = json!(level)
            }
            check(
                ui,
                "Copiar capturas al portapapeles",
                &mut c["screenshotCopy"],
            );
            check(ui, "Abrir en bandeja", &mut c["startMinimized"]);
            ui.separator();
            ui.strong("Grabación continua");
            field(ui, "Iniciar / detener", &mut c["continuousToggleKey"]);
            field(ui, "Destacar", &mut c["continuousMarkerKey"]);
            ui.weak("Dejá los campos vacíos para usar solo botones. Ejemplo   Ctrl+F11");
            ui.separator();
            ui.label(format!("Clipper · Rust   {}", env!("CARGO_PKG_VERSION")));
            if self.updater.show(ui, !pending() && self.long.is_none()) {
                self.quit = true;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close)
            }
            ui.hyperlink_to(
                "Versiones en GitHub",
                "https://github.com/monzabj/cliply/releases",
            );
            if ui
                .add_enabled(
                    !pending() && self.long.is_none(),
                    Button::new("Salir de Clipper"),
                )
                .clicked()
            {
                self.quit = true;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close)
            }
        });
    }
    fn recording(&mut self, ctx: &egui::Context) {
        if self.dialog {
            egui::Window::new("Grabación continua")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0., 0.))
                .show(ctx, |ui| {
                    field(ui, "Nombre", &mut self.cfg["continuousName"]);
                    ui.horizontal(|ui| {
                        ui.label(txt(&self.cfg, "continuousDir"));
                        folder_button(ui, &mut self.cfg["continuousDir"]);
                    });
                    let src = &mut self.cfg["continuousSource"];
                    egui::ComboBox::from_id_salt("choice")
                        .selected_text(txt(src, "name"))
                        .show_ui(ui, |ui| {
                            for s in &self.choices {
                                ui.selectable_value(src, s.clone(), txt(s, "name"));
                            }
                        });
                    ui.horizontal(|ui| {
                        if action(ui, "Iniciar grabación") {
                            if let Err(e) = self.begin() {
                                self.notify(e.to_string())
                            }
                        }
                        if ui.button("Cancelar").clicked() {
                            self.dialog = false
                        }
                    });
                });
        }
    }
    fn benchmark(&mut self, ctx: &egui::Context) {
        let d = profile();
        let Ok(step) = fs::read_to_string(d.join("step")) else {
            return;
        };
        if step == self.stage {
            return;
        }
        match step.as_str() {
            "idle" => {}
            "one" | "two" => {
                for (i, s) in self.session.iter_mut().enumerate() {
                    s.wanted = i == 0 || step == "two";
                    s.tick(&self.cfg);
                }
                if self
                    .session
                    .iter()
                    .any(|s| s.wanted && s.feed.as_ref().is_none_or(|f| f.seconds() < 0.5))
                {
                    return;
                }
            }
            "save" => self.quick(),
            "play" => {
                for s in &mut self.session {
                    s.wanted = false;
                    s.feed = None
                }
                let Some(row) = self.rows.iter().find(|r| r["id"] == "pattern") else {
                    return;
                };
                self.paints = 0;
                self.player = Some(Player::open(&self.base, row.clone()).unwrap());
            }
            "stop" => {
                self.player = None;
                for s in &mut self.session {
                    s.wanted = false;
                    s.feed = None
                }
            }
            "exit" => {
                if let Some(p) = &self.player {
                    let _ = atomic(
                        &d.join("frames"),
                        &json!([p.count, p.dropped, p.pos, self.paints]),
                    );
                }
                self.quit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
            }
            _ => return,
        }
        self.stage = step;
        let _ = fs::write(d.join("done"), &self.stage);
    }
}
fn key(s: &J, h: &str) -> J {
    json!({"id":format!("key-{}",now()),"sessionId":s["id"],"accelerator":h,"action":"clip","pinned":true,"target":s["source"],"durationSec":30})
}
fn reveal(p: &Path, select: bool) {
    let mut cmd = Command::new("explorer.exe");
    if select {
        cmd.arg("/select,");
    }
    let _ = cmd.arg(p).spawn();
}
fn confirm(t: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title("Confirmar")
        .set_description(t)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}
impl Drop for App {
    fn drop(&mut self) {
        self.stop_helpers();
        if let Some(l) = self.long.take() {
            let _ = l.feed.stop(self.base.clone(), l.dir, l.name, l.markers);
        }
    }
}

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        IsIconic, KillTimer, PostMessageW, SetTimer, ShowWindow, SW_SHOW, WM_PAINT,
    },
};
pub struct Host {
    app: Rc<RefCell<App>>,
    timer: usize,
}
type WindowState = (Weak<RefCell<App>>, egui::Context, isize);
pub fn parent() -> Option<HWND> {
    BACKGROUND.with(|b| b.borrow().as_ref().map(|s| HWND(s.2 as _)))
}
thread_local! {
 static BACKGROUND:RefCell<Option<WindowState>>=const{RefCell::new(None)};
}
// Winit suspends normal painting while the window is hidden. Service the
// recording watchdog and shortcuts directly on its Win32 thread instead.
unsafe extern "system" fn pulse(_: HWND, _: u32, _: usize, _: u32) {
    BACKGROUND.with(|slot| {
        let state = slot.borrow();
        let Some((weak, ctx, raw)) = state.as_ref() else {
            return;
        };
        let Some(app) = weak.upgrade() else { return };
        let Ok(mut a) = app.try_borrow_mut() else {
            return;
        };
        let hwnd = HWND(*raw as _);
        if !a.hidden && !IsIconic(hwnd).as_bool() {
            return;
        }
        let hidden = a.hidden;
        a.tick(ctx);
        if hidden && !a.hidden {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if a.quit
            || !a.hidden && hidden
            || a.bench && a.player.as_ref().is_some_and(|p| p.needs_paint())
        {
            let _ = PostMessageW(Some(hwnd), WM_PAINT, WPARAM(0), LPARAM(0));
        }
    });
}
impl Host {
    pub fn new(cc: &eframe::CreationContext, c: J, icon: egui::IconData) -> Result<Self> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let app = Rc::new(RefCell::new(App::new(cc, c, icon)?));
        let RawWindowHandle::Win32(w) = cc.window_handle().unwrap().as_raw() else {
            bail!("Solo Windows")
        };
        BACKGROUND.with(|s| {
            *s.borrow_mut() = Some((Rc::downgrade(&app), cc.egui_ctx.clone(), w.hwnd.get()))
        });
        let interval = 60;
        let timer = unsafe { SetTimer(None, 0, interval, Some(pulse)) };
        ensure!(timer != 0, "Error de temporizador");
        Ok(Self { app, timer })
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(None, self.timer);
        }
        BACKGROUND.with(|s| *s.borrow_mut() = None);
    }
}
impl eframe::App for Host {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            unsafe { self.app.borrow().gpu.free(gl) }
        }
    }
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.borrow_mut().update(ctx, frame);
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.tick(ctx);
        self.window(ctx);
        if self.hidden {
            if self.quit {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
            }
            if self.bench {
                if let Some(p) = &mut self.player {
                    self.paints += 1;
                    if self.paints == 45 && std::env::var_os("CLIPPER_TEST_SCREEN").is_some() {
                        ctx.send_viewport_cmd(
                            egui::ViewportCommand::Screenshot(Default::default()),
                        );
                    }
                    if self.paints > 45 && self.paints < 55 {
                        ctx.input(|i| {
                            for e in &i.events {
                                if let egui::Event::Screenshot { image, .. } = e {
                                    let data = image
                                        .pixels
                                        .iter()
                                        .flat_map(|p| p.to_array())
                                        .collect::<Vec<_>>();
                                    let _ = image::save_buffer(
                                        profile().join("ui.png"),
                                        &data,
                                        image.width() as _,
                                        image.height() as _,
                                        image::ColorType::Rgba8,
                                    );
                                }
                            }
                        });
                    }
                    viewer(ctx, &self.base, p, &self.tx, &self.gpu);
                }
            }
            return;
        }
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if escape {
            if self.dialog {
                self.dialog = false
            } else if self.player.as_ref().is_some_and(|p| p.full) {
                self.player.as_mut().unwrap().full = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false))
            } else if self.player.is_some() {
                self.player = None
            } else {
                self.selected.clear()
            }
        }
        if now() < self.until {
            egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                ui.colored_label(GOLD, &self.note);
            });
        }
        if let Some(p) = &mut self.player {
            if viewer(ctx, &self.base, p, &self.tx, &self.gpu) {
                self.player = None;
            }
            return;
        }
        egui::TopBottomPanel::top("nav")
            .frame(
                egui::Frame::new()
                    .fill(C::from_rgb(23, 24, 29))
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Clipper").size(21.).strong().color(GOLD));
                    for (i, name) in ["Clips", "Captura", "Ajustes"].iter().enumerate() {
                        let title = if i == 2
                            && matches!(
                                self.updater,
                                update::State::Available(_) | update::State::Ready(_)
                            ) {
                            "Ajustes · Actualización"
                        } else {
                            *name
                        };
                        if ui.selectable_value(&mut self.tab, i, title).clicked() {
                            if i == 1 {
                                self.refresh()
                            }
                            if i == 2 {
                                self.mics = audio::microphones()
                            }
                        }
                    }
                    ui.separator();
                    let active = self.session.iter().any(|s| s.wanted);
                    if active {
                        if let Some(f) = self
                            .session
                            .iter()
                            .filter(|s| s.wanted)
                            .filter_map(|s| {
                                s.feed
                                    .as_ref()
                                    .map(|f| ((f.seconds() / s.length as f64).min(1.), s.length))
                            })
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                        {
                            ui.add(
                                egui::ProgressBar::new(f.0 as f32)
                                    .desired_width(124.)
                                    .fill(C::from_rgb(97, 71, 15))
                                    .text(format!("{} / {} s", (f.0 * f.1 as f64) as u64, f.1)),
                            );
                        }
                        if self.input.is_some() {
                            ui.colored_label(MINT, "Inputs");
                        }
                        if action(ui, "Guardar clip") {
                            self.quick()
                        }
                    }
                    if ui
                        .button(if active { "Parar" } else { "Empezar" })
                        .clicked()
                    {
                        for s in &mut self.session {
                            s.wanted = !active && s.config["source"].is_object()
                        }
                    }
                    if let Some(l) = &self.long {
                        ui.colored_label(GOLD, format!("REC  {}", clock(l.feed.seconds())));
                        if ui.button("Destacar").clicked() {
                            self.mark()
                        }
                        if ui.button("Finalizar").clicked() {
                            self.finish()
                        }
                    } else if ui.button("Grabar").clicked() {
                        self.refresh();
                        self.dialog = true;
                        if txt(&self.cfg, "continuousDir").is_empty() {
                            self.cfg["continuousDir"] = json!(self.base)
                        }
                        if txt(&self.cfg, "continuousName").is_empty() {
                            self.cfg["continuousName"] = json!(chrono::Local::now()
                                .format("Sesión %d-%m-%Y %H-%M")
                                .to_string())
                        }
                        if !self.cfg["continuousSource"].is_object() {
                            self.cfg["continuousSource"] =
                                self.choices.first().cloned().unwrap_or_default();
                        }
                    }
                });
                if !self.failures.is_empty() {
                    ui.colored_label(
                        GOLD,
                        format!("Atajos en uso o inválidos   {}", self.failures.join(" · ")),
                    );
                }
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .inner_margin(18)
                    .fill(C::from_rgb(15, 16, 20)),
            )
            .show(ctx, |ui| match self.tab {
                1 => self.sources(ui),
                2 => self.settings(ui),
                _ => self.gallery(ui),
            });
        self.recording(ctx);
    }
}
fn viewer(
    ctx: &egui::Context,
    base: &Path,
    p: &mut Player,
    tx: &Sender<String>,
    gpu: &Arc<video::Pipeline>,
) -> bool {
    let mut close = false;
    let busy = p.saving.load(std::sync::atomic::Ordering::Relaxed);
    let path = file(base, &p.row, "fileName").unwrap();
    if !p.full {
        egui::TopBottomPanel::top("title").show(ctx, |ui| {
            ui.add_space(4.);
            ui.horizontal(|ui| {
                if ui.button("‹  Biblioteca").clicked() {
                    close = true
                }
                let mut name = txt(&p.row, "title").to_owned();
                ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(&mut name)
                        .desired_width((ui.available_width() - 150.).max(100.)),
                );
                if !busy && !name.trim().is_empty() && name != txt(&p.row, "title") {
                    p.row["title"] = json!(name);
                    p.renamed = true
                }
                if !busy && p.renamed && ui.button("Guardar título").clicked() {
                    let result = list(base).and_then(|rows| {
                        let mut r = rows
                            .into_iter()
                            .find(|r| r["id"] == p.row["id"])
                            .context("No se encontró el clip")?;
                        r["title"] = p.row["title"].clone();
                        r["displayName"] = r["title"].clone();
                        commit(base, &r, false)
                    });
                    match result {
                        Ok(()) => {
                            p.renamed = false;
                            p.row["displayName"] = p.row["title"].clone();
                            let _ = tx.send("Título guardado".into());
                        }
                        Err(e) => {
                            let _ = tx.send(format!("Error · {e}"));
                        }
                    }
                }
            });
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Guardando…");
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    if !p.shot {
                        if action(ui, "Guardar cambios") {
                            p.save("save", tx.clone())
                        }
                        if p.row["savedEdit"].is_object()
                            && ui.button("Restaurar original").clicked()
                        {
                            p.save("restore", tx.clone())
                        }
                        if ui.button("Nuevo recorte").clicked() {
                            p.save("new", tx.clone())
                        }
                    }
                    if ui.button("Carpeta").clicked() {
                        reveal(&path, true)
                    }
                    if ui.button("Copiar archivo").clicked() {
                        let result =
                            arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&[&path]));
                        let _ = tx.send(
                            result
                                .map(|_| "Archivo copiado".into())
                                .unwrap_or_else(|e| format!("Error · {e}")),
                        );
                    }
                    if ui.button("Exportar").clicked() {
                        if let Some(dst) = rfd::FileDialog::new()
                            .set_file_name(txt(&p.row, "fileName"))
                            .save_file()
                        {
                            if let Err(e) = copy_new(&path, &dst) {
                                let _ = tx.send(format!("Error · {e}"));
                            }
                        }
                    }
                    if ui.button("Papelera").clicked()
                        && confirm("¿Mover el archivo y sus pistas a la papelera?")
                    {
                        close = true;
                        let r = p.row.clone();
                        let base = base.to_owned();
                        job(tx.clone(), move || {
                            thread::sleep(Duration::from_millis(300));
                            transfer(&base, &r, None, true)?;
                            Ok("Movido a la papelera".into())
                        });
                    }
                });
                if p.map.track.is_object() {
                    ui.horizontal_wrapped(|ui| {
                        if ui.checkbox(&mut p.map.show, "Inputs").changed() {
                            p.seek(p.pos, p.playing)
                        }
                        if p.map.show {
                            let old = p.map.prefs.clone();
                            let mut rgb = p.map.tint();
                            let m = &mut p.map.prefs;
                            select(
                                ui,
                                "tipo",
                                &mut m["mode"],
                                &[
                                    ("auto", "Automático"),
                                    ("pad", "Control"),
                                    ("kbm", "Teclado"),
                                ],
                            );
                            select(
                                ui,
                                "estilo",
                                &mut m["skin"],
                                &[("basic", "Clásico"), ("ps", "PS5"), ("xbox", "Xbox")],
                            );
                            select(
                                ui,
                                "teclado",
                                &mut m["keyboard"],
                                &[
                                    ("compact", "WASD"),
                                    ("gaming", "Ampliado"),
                                    ("sixty", "60%"),
                                    ("full", "Completo"),
                                ],
                            );
                            let mut scale = m["scale"].as_f64().unwrap_or(40.);
                            if ui
                                .add(egui::Slider::new(&mut scale, 10.0..=100.).suffix("%"))
                                .changed()
                            {
                                m["scale"] = json!(scale)
                            }
                            if ui.color_edit_button_srgb(&mut rgb).changed() {
                                m["color"] =
                                    json!(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
                            }
                            for (x, t) in [(0., "Izq."), (1., "Der.")] {
                                if ui.button(t).clicked() {
                                    m["x"] = json!(x);
                                    m["y"] = json!(1.);
                                }
                            }
                            if old != p.map.prefs {
                                p.invalidate()
                            }
                        }
                    });
                }
            }
        });
    }
    if !p.shot && !busy {
        egui::TopBottomPanel::bottom("playback").show(ctx, |ui| {
            let mut seek = if !p.full && ctx.screen_rect().height() > 580. {
                p.strip(ui)
            } else {
                None
            };
            ui.horizontal(|ui| {
                if ui
                    .button(if p.playing { "Pausa" } else { "Play" })
                    .clicked()
                    || !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space))
                {
                    p.seek(p.pos, !p.playing)
                }
                ui.label(format!("{} / {}", clock(p.pos), clock(p.dur)));
                let mut t = p.pos;
                ui.spacing_mut().slider_width = (ui.available_width() - 290.).max(60.);
                if ui
                    .add(egui::Slider::new(&mut t, 0.0..=p.dur).show_value(false))
                    .changed()
                {
                    seek = Some(t)
                }
                ui.spacing_mut().slider_width = 70.;
                if ui
                    .add(
                        egui::Slider::new(&mut p.volume, 0.0..=1.)
                            .text("Vol")
                            .show_value(false),
                    )
                    .changed()
                {
                    seek = Some(t)
                }
                egui::ComboBox::from_id_salt("rate")
                    .width(55.)
                    .selected_text(format!("{}×", p.speed))
                    .show_ui(ui, |ui| {
                        for v in [0.5, 0.75, 1., 1.25, 1.5, 2.] {
                            if ui
                                .selectable_value(&mut p.speed, v, format!("{v}×"))
                                .changed()
                            {
                                seek = Some(t)
                            }
                        }
                    });
                if ui
                    .button(if p.full { "Volver" } else { "Ampliar" })
                    .clicked()
                {
                    p.full = !p.full;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(p.full));
                }
            });
            if !p.full {
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() * 0.5 - 142.).max(60.);
                    if ui
                        .add(
                            egui::Slider::new(&mut p.left, 0.0..=(p.right - 0.1).max(0.))
                                .text("Inicio")
                                .suffix(" s"),
                        )
                        .changed()
                    {
                        seek = Some(p.left)
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut p.right, (p.left + 0.1).min(p.dur)..=p.dur)
                                .text("Fin")
                                .suffix(" s"),
                        )
                        .changed()
                    {
                        seek = Some((p.right - 0.25).max(p.left))
                    }
                    if ui.button("Restablecer").clicked() {
                        p.left = 0.;
                        p.right = p.dur;
                    }
                });
                if !items(&p.row["markers"]).is_empty() {
                    egui::ScrollArea::horizontal()
                        .id_salt("markers")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for m in items(&p.row["markers"]) {
                                    let t = m["timeSec"].as_f64().unwrap_or(0.);
                                    if ui
                                        .button(format!("{}   {}", clock(t), txt(m, "label")))
                                        .clicked()
                                    {
                                        seek = Some(t)
                                    }
                                }
                            })
                        });
                }
                egui::ScrollArea::horizontal()
                    .id_salt("layers")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let apps = p.row["audioApps"].clone();
                            if !p.row["mix"].is_object() {
                                p.row["mix"] = json!({})
                            }
                            let mic = p.row["micFile"].is_string();
                            let mix = &mut p.row["mix"];
                            let mut slider = |lab: &str, o: &mut J, k: &str, mute: &str| {
                                if !o.is_object() {
                                    *o = json!({})
                                }
                                let mut n = o[k].as_f64().unwrap_or(1.) * 100.;
                                let mut muted = o[mute] == true;
                                if ui
                                    .checkbox(&mut muted, lab)
                                    .on_hover_text("Silenciar")
                                    .changed()
                                {
                                    o[mute] = json!(muted);
                                    seek = Some(p.pos)
                                }
                                if ui
                                    .add(
                                        egui::Slider::new(&mut n, 0.0..=150.).suffix("%").integer(),
                                    )
                                    .changed()
                                {
                                    o[k] = json!(n / 100.);
                                    seek = Some(p.pos)
                                }
                            };
                            if mic {
                                slider("Micrófono", mix, "mic", "micMuted")
                            }
                            slider("Computadora", mix, "game", "gameMuted");
                            for a in items(&apps) {
                                slider(
                                    txt(a, "name"),
                                    &mut mix["apps"][txt(a, "id")],
                                    "volume",
                                    "muted",
                                )
                            }
                        })
                    });
            }
            if let Some(t) = seek {
                p.seek(t, p.playing)
            }
        });
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(C::BLACK))
        .show(ctx, |ui| p.draw(ui, ui.available_rect_before_wrap(), gpu));
    close
}

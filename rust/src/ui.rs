use super::*;
#[path = "preferences.rs"]
mod preferences;
#[path = "shell.rs"]
mod shell;
#[path = "sources.rs"]
mod sources;
use capture::{Feed, Session};
use egui::{vec2, Button, RichText, Ui};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use player::Player;
use std::collections::{HashMap, HashSet};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    TrayIcon, TrayIconBuilder,
};
const GOLD: C = C::from_rgb(255, 181, 0);
const MINT: C = C::from_rgb(126, 237, 184);
const SURF: C = C::from_rgb(30, 32, 38);
fn library_scroll() -> egui::ScrollArea {
    egui::ScrollArea::vertical()
        .id_salt("library-body")
        .auto_shrink([false, false])
}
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
#[cfg(test)]
#[test]
fn wheel_scrolls_even_on_empty_right_side() {
    let ctx = egui::Context::default();
    let mut offset = 0.;
    for step in 0..5 {
        let mut events = vec![egui::Event::PointerMoved(egui::pos2(1450., 220.))];
        if step == 2 {
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -65.),
                modifiers: Default::default(),
            });
        }
        let _ = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(1600., 860.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let out = library_scroll().show(ui, |ui| {
                        for _ in 0..30 {
                            ui.allocate_space(vec2(250., 190.));
                        }
                    });
                    assert!(out.inner_rect.width() > 1500.);
                    offset = out.state.offset.y;
                });
            },
        );
    }
    assert!(offset > 0.);
}
fn select(ui: &mut Ui, id: &str, value: &mut J, choices: &[(&str, &str)]) {
    let label = choices
        .iter()
        .find(|(k, _)| *k == txtv(value))
        .map(|(_, s)| *s)
        .unwrap_or(tr("Elegir", "Select"));
    egui::ComboBox::from_id_salt(id)
        .width(if id == "language" { 146. } else { 90. })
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
    if ui.button(tr("Elegir carpeta", "Choose folder")).clicked() {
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
fn tray_icon(recording: bool) -> Result<tray_icon::Icon> {
    let bytes = if recording {
        include_bytes!("../../public/tray-rec-32.png").as_slice()
    } else {
        include_bytes!("../../public/tray-idle-32.png").as_slice()
    };
    let image = image::load_from_memory(bytes)?.to_rgba8();
    let (width, height) = image.dimensions();
    Ok(tray_icon::Icon::from_rgba(image.into_raw(), width, height)?)
}
pub struct App {
    hover: Option<(String, Instant, Option<Player>)>,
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
    source_filter: Option<(String, String)>,
    query: String,
    sort: usize,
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
    pressed: Receiver<u32>,
    cues: Arc<std::sync::Mutex<HashMap<u32, audio::Cue>>>,
    failures: Vec<String>,
    tray: TrayIcon,
    tray_recording: bool,
    quit: bool,
    hidden: bool,
    game: String,
    game_at: i64,
    jump_inputs: bool,
    previews: sources::Previews,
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
    pub fn new(cc: &eframe::CreationContext, c: J) -> Result<Self> {
        language(&c);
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
        shell::theme(ctx);
        let menu = Menu::new();
        for (id, label) in [
            ("open", tr("Abrir Clipper", "Open Clipper")),
            ("save", tr("Guardar clip", "Save clip")),
            ("exit", tr("Salir", "Quit")),
        ] {
            menu.append(&MenuItem::with_id(id, label, true, None))?;
        }
        let tray = TrayIconBuilder::new()
            .with_icon(tray_icon(false)?)
            .with_tooltip("Clipper")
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
        let (press, pressed) = unbounded();
        let cues = Arc::new(std::sync::Mutex::new(HashMap::<u32, audio::Cue>::new()));
        let sounds = cues.clone();
        let wake = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state != HotKeyState::Pressed {
                return;
            }
            if let Some(sound) = sounds.lock().unwrap().get(&event.id).cloned() {
                sound.play()
            }
            let _ = press.send(event.id);
            wake.request_repaint();
        }));
        let mut a = Self {
            pressed,
            cues,
            hover: None,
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
            source_filter: None,
            query: String::new(),
            filter: 0,
            sort: 0,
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
            tray,
            tray_recording: false,
            quit: false,
            hidden: false,
            choices: vec![],
            game: String::new(),
            game_at: 0,
            jump_inputs: bench && std::env::var_os("CLIPPER_TEST_SETTINGS").is_some(),
            previews: Default::default(),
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
        self.previews = Default::default();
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
        let clip = audio::Cue::configured(&self.cfg, false);
        let shot = audio::Cue::configured(&self.cfg, true);
        let mut sounds = HashMap::new();
        for k in keys {
            let name = txt(&k, "accelerator").replace("CommandOrControl", "Ctrl");
            if let Ok(key) = name.parse::<HotKey>() {
                if self.manager.register(key).is_ok() {
                    if !self.bench {
                        let sound = match txt(&k, "action") {
                            "clip" => clip.clone(),
                            "shot" | "shot-copy" => shot.clone(),
                            _ => None,
                        };
                        if let Some(sound) = sound {
                            sounds.insert(key.id(), sound);
                        }
                    }
                    self.keys.push((key, k));
                    continue;
                }
            }
            self.failures.push(name);
        }
        *self.cues.lock().unwrap() = sounds;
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
        login(&self.cfg)?;
        language(&self.cfg);
        self.register();
        self.session = items(&self.cfg["sessions"])
            .iter()
            .map(|s| Session::new(s, &self.cfg))
            .collect();
        self.stop_helpers();
        self.base = dir;
        self.source_filter = None;
        self.selected.clear();
        self.reload();
        self.notify(tr("Ajustes guardados", "Settings saved"));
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
        if !live || self.cfg["rustInputs"] != true {
            if let Some(history) = self.input.take() {
                history.stop()
            }
        }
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
        if !self.bench {
            if let Some(cue) = audio::Cue::configured(&self.cfg, false) {
                cue.play()
            }
        }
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
            self.notify(tr("Destacado guardado", "Highlight saved"))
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
    fn update_tray(&mut self) {
        let recording = self.long.is_some()
            || self
                .session
                .iter()
                .any(|s| s.wanted && s.feed.as_ref().is_some_and(|feed| feed.seconds() > 0.));
        if self.tray_recording != recording {
            if let Ok(icon) = tray_icon(recording) {
                let _ = self.tray.set_icon(Some(icon));
                let _ = self.tray.set_tooltip(Some(if recording {
                    tr("Clipper · Grabando", "Clipper · Recording")
                } else {
                    "Clipper"
                }));
                self.tray_recording = recording;
            }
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
            self.update_tray();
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
            if s.starts_with("Clip guardado") && self.cfg["pruneEnabled"] == true {
                let b = self.base.clone();
                let lim =
                    self.cfg["diskLimitGB"].as_u64().unwrap_or(0).min(100000) * 1024 * 1024 * 1024;
                let tx = self.tx.clone();
                thread::spawn(move || match prune(&b, lim) {
                    Ok(0) => {}
                    Ok(n) => {
                        let _ = tx.send(format!("{n} clips antiguos en la papelera"));
                    }
                    Err(e) => {
                        let _ = tx.send(format!("Error · {e}"));
                    }
                });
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
        while let Ok(id) = self.pressed.try_recv() {
            if let Some((_, key)) = self.keys.iter().find(|(k, _)| k.id() == id).cloned() {
                self.hotkey(&key)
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
    fn continuous_bar(&mut self, ui: &mut Ui) {
        if let Some(l) = &self.long {
            ui.colored_label(GOLD, format!("REC  {}", clock(l.feed.seconds())));
            if ui.button(tr("Destacar", "Highlight")).clicked() {
                self.mark()
            }
            if ui.button(tr("Finalizar", "Finish")).clicked() {
                self.finish()
            }
        } else if ui
            .button(tr(
                "\u{e7c8}  Grabación continua",
                "\u{e7c8}  Continuous recording",
            ))
            .clicked()
        {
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
                self.cfg["continuousSource"] = self.choices.first().cloned().unwrap_or_default();
            }
        }
    }
    fn gallery(&mut self, ui: &mut Ui) {
        let mut previewing = false;
        let toolbar_width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
ui.heading(RichText::new("Clips").size(22.).strong());
 let total=self.rows.iter().map(|r|r["sizeBytes"].as_u64().unwrap_or_default()).sum::<u64>();
 if toolbar_width>1040.{ui.label(RichText::new(if total>=1_000_000_000{format!("{:.1} GB",total as f64/1e9)}else{format!("{:.0} MB",total as f64/1e6)}).monospace().size(11.).color(C::from_gray(152)));}
 ui.spacing_mut().item_spacing.x=5.;ui.add_space(10.);
 for (i,title) in [tr("Todo","All"),"Clips",tr("Capturas","Screenshots")].iter().enumerate(){
 let n=self.rows.iter().filter(|r|match i{1=>r["kind"]!="shot",2=>r["kind"]=="shot",_=>true}).count();
 let active=self.filter==i; if ui.add(Button::new(RichText::new(format!("{title}   {n}")).color(if active{GOLD}else{C::from_gray(184)})).fill(if active{C::from_rgb(49,39,19)}else{C::TRANSPARENT}).stroke(egui::Stroke::NONE).corner_radius(14.)).clicked(){self.filter=i;self.selected.clear()}
 }
 ui.add_space(7.);ui.separator();ui.add_space(4.);
 for(i,title) in [tr("Recientes","Recent"),tr("Juego","Game"),tr("Tamaño","Size")].iter().enumerate(){ui.selectable_value(&mut self.sort,i,*title);}
 let remaining=ui.available_size_before_wrap().x;
 let search_width=if remaining<432.&&remaining>359.{130.}else{195.};
 let tools=search_width+232.;
 if remaining>tools{ui.add_space(remaining-tools)}else{ui.end_row();}
 if ui.button(if self.cfg["previewSound"]==true{"\u{e767}"}else{"\u{e74f}"}).on_hover_text(tr("Sonido de vista previa","Preview sound")).clicked(){self.cfg["previewSound"]=json!(self.cfg["previewSound"]!=true);}
 ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(tr("Buscar juego, ventana","Search game or window")).desired_width(search_width).margin(egui::Margin::symmetric(10,5)));
 ui.menu_button("\u{e712}",|ui|{
 let all=tr("Todos los juegos y pantallas","All games and displays");
 let label=self.source_filter.as_ref().map(|(_,n)|n.clone()).unwrap_or_else(||all.to_string());
 egui::ComboBox::from_id_salt("gallery-filter").selected_text(label).width(155.).show_ui(ui,|ui|{
 ui.selectable_value(&mut self.source_filter,None,all);
 for (k,title) in [("app",tr("Juegos","Games")),("name",tr("Fuentes","Sources"))]{
 let names:std::collections::BTreeSet<_>=self.rows.iter().map(|r|txt(&r["source"],k)).filter(|s|!s.is_empty()).collect();
 if !names.is_empty(){ui.separator();ui.weak(title);}
 for name in names{ui.selectable_value(&mut self.source_filter,Some((k.to_owned(),name.to_owned())),name);}
 }
 });

 ui.selectable_value(&mut self.filter,3,tr("Grabaciones","Recordings"));
             ui.menu_button(tr("Importar Medal","Import from Medal"),|ui|{
 check(ui,tr("Incluir capturas","Include screenshots"),&mut self.cfg["importShots"]);
 for (text,moving) in [(tr("Copiar desde carpetas…","Copy from folders…"),false),(tr("Mover desde carpetas…","Move from folders…"),true)]{
 if ui.button(text).clicked(){
 ui.close_menu();
 if let Some(roots)=rfd::FileDialog::new().pick_folders(){
 let b=self.base.clone();let shots=self.cfg["importShots"]==true;
 self.notify("Analizando archivos de Medal…");
 job(self.tx.clone(),move||{
 let scan=scan_medal(&b,&roots,shots)?;
 if scan.files.is_empty(){return Ok("No hay archivos nuevos".into())}
 let detail=if moving{tr("Mover y enviar originales verificados a la papelera","Move files and recycle verified originals")}else{tr("Copiar y conservar los originales","Copy and keep original files")};
 if !confirm(&format!("{} videos, {} capturas, {} duplicados omitidos. {:.2} GiB.\n{}\n\n{}",scan.files.len()-scan.shots,scan.shots,scan.duplicates,scan.bytes as f64/1073741824.,detail,roots.iter().map(|r|r.display().to_string()).collect::<Vec<_>>().join("\n"))){return Ok("Importación cancelada".into())}
 Ok(format!("{} archivos importados",import_medal(&b,scan,moving)?))
 });
 }
 }
 }
 });

 });
 if ui.button(tr("\u{e8b7}  Abrir carpeta","\u{e8b7}  Open folder")).clicked() {
                reveal(&self.base, false);
            }
        });
        if self.loading.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Cargando biblioteca…", "Loading library…"));
            });
            return;
        }
        if let Some(e) = &self.error {
            ui.colored_label(GOLD, e);
            if ui.button(tr("Reintentar", "Retry")).clicked() {
                self.reload()
            }
            return;
        }
        if self.rows.is_empty() {
            ui.add_space(100.);
            ui.vertical_centered(|ui| {
                ui.heading(tr("Tu primer clip", "Your first clip"));
                ui.label(tr(
                    "Elegí una pantalla y configurá tu atajo de captura.",
                    "Select a display and configure a shortcut.",
                ));
                if action(ui, tr("Elegir pantalla", "Select display")) {
                    self.tab = 1
                }
            });
            return;
        }
        let query = self.query.to_lowercase();
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .filter(|r| {
                self.source_filter
                    .as_ref()
                    .is_none_or(|(k, name)| txt(&r["source"], k) == name)
            })
            .filter(|r| match self.filter {
                1 => r["kind"] != "shot",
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
        if rows.is_empty() {
            ui.weak(tr("No hay coincidencias", "No matches"));
        }
        self.selected
            .retain(|id| rows.iter().any(|r| txt(r, "id") == id));
        if !self.selected.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(GOLD, format!("{} seleccionados", self.selected.len()));
                if ui.button(tr("Todos", "Select all")).clicked() {
                    self.selected
                        .extend(rows.iter().map(|r| txt(r, "id").to_owned()));
                }
                for (title, remove, copy) in [
                    (tr("Copiar a…", "Copy to…"), false, true),
                    (tr("Mover a…", "Move to…"), true, true),
                    (tr("Papelera", "Recycle Bin"), true, false),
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
                if ui.button(tr("Cancelar", "Cancel")).clicked() {
                    self.selected.clear()
                }
            });
        }

        let group = |r: &J| match self.sort {
            1 => txt(&r["source"], "app").to_string(),
            2 => tr("Tamaño", "Size").to_string(),
            _ => chrono::DateTime::parse_from_rfc3339(txt(r, "createdAt"))
                .map(|x| x.with_timezone(&chrono::Local).date_naive().to_string())
                .unwrap_or_default(),
        };
        if self.sort == 1 {
            rows.sort_by_cached_key(|r| group(r).to_lowercase())
        }
        if self.sort == 2 {
            rows.sort_by_key(|r| std::cmp::Reverse(r["sizeBytes"].as_u64().unwrap_or(0)))
        }
        let mut requested = None;
        let today = chrono::Local::now().date_naive();
        ui.add_space(9.);
        library_scroll().show(ui, |ui| {
            let grid = (ui.available_width() - 6.).max(1.);
            ui.set_min_width(grid);
            let cols = (((grid + 16.) / 278.) as usize).max(1);
            let width = ((grid + 16.) / cols as f32 - 16.).floor();
            let h = width * 0.5625 + 64.;
            let mut start = 0;
            while start < rows.len() {
                let key = group(rows[start]);
                let mut end = start + 1;
                while end < rows.len() && group(rows[end]) == key {
                    end += 1
                }
                let title = if key == today.to_string() {
                    tr("Hoy", "Today")
                } else if key == today.pred_opt().unwrap().to_string() {
                    tr("Ayer", "Yesterday")
                } else if key.is_empty() {
                    tr("Otros", "Other")
                } else {
                    &key
                };
                ui.horizontal(|ui| {
                    let date = chrono::NaiveDate::parse_from_str(title, "%Y-%m-%d")
                        .ok()
                        .filter(|_| self.sort == 0)
                        .map(|d| d.format("%d/%m/%Y").to_string());
                    ui.label(
                        RichText::new(date.as_deref().unwrap_or(title))
                            .size(15.)
                            .strong(),
                    );
                    ui.label(
                        RichText::new((end - start).to_string())
                            .size(12.)
                            .color(C::from_gray(145)),
                    );
                    let (line, _) = ui.allocate_exact_size(
                        vec2(ui.available_width().max(0.), 1.),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(line, 0., C::from_rgb(35, 37, 41));
                });
                for slice in rows[start..end].chunks(cols) {
                    if !ui.is_rect_visible(egui::Rect::from_min_size(
                        ui.cursor().min,
                        vec2(ui.available_width(), h),
                    )) {
                        ui.allocate_space(vec2(width, h));
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.;
                        for r in slice {
                            let id = txt(r, "id").to_owned();
                            let selected = self.selected.contains(&id);
                            ui.allocate_ui_with_layout(
                                vec2(width, h),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    let (_, rect) = ui.allocate_space(vec2(width, width * 0.5625));
                                    let resp = ui
                                        .interact(
                                            egui::Rect::from_min_size(
                                                rect.min,
                                                vec2(width, h - 6.),
                                            ),
                                            ui.make_persistent_id(("clip-card", &id)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if let Some(command) = card_menu(&resp, r["kind"] == "shot") {
                                        requested = Some((command, (*r).clone()));
                                    }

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
                                        let sz =
                                            sz * (rect.width() / sz.x).min(rect.height() / sz.y);
                                        egui::Image::new(tex).corner_radius(10.).paint_at(
                                            ui,
                                            egui::Rect::from_center_size(rect.center(), sz)
                                                .shrink(1.),
                                        );
                                    } else if self.requests.insert(id.clone()) {
                                        let path = if r["kind"] == "shot"
                                            && !r["thumbnail"].is_string()
                                        {
                                            file(&self.base, r, "fileName").ok()
                                        } else if safe(txt(r, "thumbnail")) {
                                            Some(
                                                self.base.join(".thumbs").join(txt(r, "thumbnail")),
                                            )
                                        } else {
                                            None
                                        };
                                        if let Some(p) = path {
                                            let _ = self.images.send((id.clone(), p));
                                        }
                                    }
                                    if resp.hovered()
                                        && !resp.secondary_clicked()
                                        && !resp.context_menu_opened()
                                        && !ui.ctx().is_context_menu_open()
                                        && r["kind"] != "shot"
                                        && self.selected.is_empty()
                                        && self.cfg["hoverPlayback"] != false
                                        && !resp.clicked()
                                    {
                                        previewing = true;
                                        if self.hover.as_ref().is_none_or(|v| v.0 != id) {
                                            self.hover = Some((id.clone(), Instant::now(), None))
                                        }
                                        let (_, when, preview) = self.hover.as_mut().unwrap();
                                        if when.elapsed() >= Duration::from_millis(420) {
                                            if preview.is_none() {
                                                let mut row = (*r).clone();
                                                if row["savedEdit"].is_object() {
                                                    row["micFile"] = J::Null;
                                                    row["mix"] = J::Null;
                                                    row["audioApps"] = J::Null;
                                                    row["savedEdit"] = J::Null;
                                                }
                                                if let Ok(mut p) = Player::open(&self.base, row) {
                                                    if self.cfg["previewSound"] != true {
                                                        p.volume = 0.;
                                                        p.seek(0., true)
                                                    }
                                                    *preview = Some(p)
                                                }
                                            }
                                            if let Some(p) = preview {
                                                p.draw(ui, rect.shrink(2.), &self.gpu)
                                            }
                                        } else {
                                            ui.ctx()
                                                .request_repaint_after(Duration::from_millis(80))
                                        }
                                    }
                                    if hover > 0. || selected {
                                        ui.painter().rect_stroke(
                                            rect,
                                            10.,
                                            egui::Stroke::new(
                                                1.5f32,
                                                if selected {
                                                    GOLD
                                                } else {
                                                    C::from_white_alpha((92. * hover) as u8)
                                                },
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if r["kind"] != "shot" {
                                        ui.painter().rect_filled(
                                            egui::Rect::from_min_size(
                                                rect.left_bottom() + vec2(7., -29.),
                                                vec2(48., 22.),
                                            ),
                                            5.,
                                            C::from_black_alpha(180),
                                        );
                                        ui.painter().text(
                                            rect.left_bottom() + vec2(15., -18.),
                                            egui::Align2::LEFT_CENTER,
                                            txt(r, "format").to_uppercase(),
                                            egui::FontId::monospace(10.),
                                            C::LIGHT_GRAY,
                                        );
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
                                    ui.painter().rect_filled(tag, 6., C::from_black_alpha(200));
                                    ui.painter().text(
                                        tag.center(),
                                        egui::Align2::CENTER_CENTER,
                                        badge,
                                        egui::FontId::monospace(12.),
                                        C::WHITE,
                                    );
                                    let check = rect.right_top() + vec2(-19., 19.);
                                    if resp.hovered() || !self.selected.is_empty() {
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
                                        if selected {
                                            ui.painter().text(
                                                check,
                                                egui::Align2::CENTER_CENTER,
                                                "✓",
                                                egui::FontId::proportional(14.),
                                                C::BLACK,
                                            );
                                        }
                                    }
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
                                    let info = format!(
                                        "{}   ·   {:.1} MB",
                                        txt(&r["source"], "name"),
                                        r["sizeBytes"].as_f64().unwrap_or(0.) / 1e6
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(info)
                                                .size(12.)
                                                .color(C::from_rgb(149, 155, 164)),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        }
                    });
                }
                start = end;
            }
        });
        if let Some((cmd, row)) = requested {
            if let Err(e) = self.card_action(cmd, row) {
                self.notify(format!("Error · {e}"))
            }
        }
        if !previewing {
            self.hover = None
        }
    }
    fn sources(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading(tr("Captura", "Capture"));
            if ui
                .button(tr("Actualizar fuentes", "Refresh sources"))
                .clicked()
            {
                self.refresh()
            }
            if action(ui, tr("Aplicar cambios", "Apply changes")) {
                if let Err(e) = self.apply() {
                    self.notify(e.to_string())
                }
            }
        });
        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
        if self.session.iter().all(|s| !s.config["source"].is_object()) {
            egui::Frame::group(ui.style()).inner_margin(14).fill(SURF).show(ui,|ui|{
                ui.strong(tr("Configurá tu primera captura","Set up your first capture"));
                ui.label(tr("Elegí una pantalla o ventana abajo para iniciar el búfer. Vamos a guardar esta configuración y asignar el primer atajo disponible para los últimos 30 segundos.","Choose a screen or window below to start buffering. Your settings will be saved with the first available shortcut for the last 30 seconds."));
                ui.label(txt(&self.cfg,"clipsDir"));folder_button(ui,&mut self.cfg["clipsDir"]);
                check(ui,tr("Audio de la computadora","Computer audio"),&mut self.cfg["captureSystemAudio"]);
                check(ui,tr("Micrófono","Microphone"),&mut self.cfg["captureMic"]);
                check(ui,tr("Separar audio por aplicación","Separate app audio"),&mut self.cfg["captureAppAudio"]);check(ui,tr("Guardar inputs junto al clip (incluye teclas y mouse en pantalla completa)","Save inputs beside the clip (includes full-screen keys and mouse)"),&mut self.cfg["rustInputs"]);
            });
        }
        ui.label(tr("Los atajos de cada pantalla quedan vinculados al dispositivo físico. Las ventanas cerradas se esperan en silencio.","Display shortcuts follow the physical device. Closed windows reconnect silently."));
            self.source_cards(ui);
            ui.separator();
            ui.strong(tr("Fuentes configuradas", "Configured sources"));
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
                        check(
                            ui,
                            tr("Inicio automático", "Auto start"),
                            &mut row["autoArm"],
                        );
                        if ui
                            .button(if s.wanted {
                                tr("Parar", "Stop")
                            } else {
                                tr("Iniciar", "Start")
                            })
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
                            ui.weak(tr("Reconectando…", "Reconnecting…"));
                        }
                        if ui.button(tr("Quitar", "Remove")).clicked() {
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
                                let mut pinned = k["pinned"] == true;
                                if ui.checkbox(&mut pinned, tr("Fijar", "Pin")).changed() {
                                    k["pinned"] = json!(pinned);
                                    k["target"] = if pinned {
                                        s.config["source"].clone()
                                    } else {
                                        J::Null
                                    };
                                }
                                select(
                                    ui,
                                    "acción",
                                    &mut k["action"],
                                    &[
                                        ("clip", "Clip"),
                                        ("shot", tr("Captura", "Capture")),
                                        ("shot-copy", tr("Solo copiar", "Copy only")),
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
                                    check(ui, tr("Principal", "Primary"), &mut k["isDefault"]);
                                }
                                if ui.button(tr("Quitar atajo", "Remove shortcut")).clicked() {
                                    remove = Some(j)
                                }
                            })
                        });
                    }
                    if let Some(j) = remove {
                        self.cfg["hotkeys"].as_array_mut().unwrap().remove(j);
                    }
                    if ui.button(tr("+ Atajo", "+ Shortcut")).clicked() {
                        self.cfg["hotkeys"]
                            .as_array_mut()
                            .unwrap()
                            .push(key(&s.config, "F10"));
                    }
                });
            }
        });
    }
    fn add_source(&mut self, source: &J) {
        let id = format!("source-{}", now());
        let config = json!({"id":id,"source":source,"name":source["name"],"autoArm":true});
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
        s.wanted = true;
        self.session.push(s);
    }
    fn settings(&mut self, ui: &mut Ui) {
        let width = (ui.available_width() - 14.).min(720.);
        let space = (ui.available_width() - width) * 0.5;
        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: space.min(127.) as i8,
                    ..Default::default()
                })
                .show(ui, |ui| {
                    let x = ui.cursor().min.x + (space - 127.).max(0.);
                    let r = egui::Rect::from_min_size(
                        egui::pos2(x, ui.cursor().min.y),
                        vec2(width, 0.),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                        ui.set_width(width);
                        self.shortcuts(ui);
                        let c = &mut self.cfg;
                        ui.separator();
                        if self.jump_inputs{ui.scroll_to_cursor(Some(egui::Align::Min)); self.jump_inputs=false;}
                        ui.add_space(6.);ui.strong(tr("General","General"));
                        preferences::group(ui,|ui|{
                            preferences::row(ui,tr("Idioma de Clipper","Clipper language"),tr("Automático usa el idioma de Windows.","Automatic follows the Windows display language."),|ui|{
                                select(ui,"language",&mut c["language"],&[("auto",tr("Automático","Automatic")),("es","Español"),("en","English")]);
                            });
                            ui.separator();
                            preferences::row(ui,tr("Carpeta de clips","Clips folder"),txt(c,"clipsDir").to_owned().as_str(),|ui|folder_button(ui,&mut c["clipsDir"]));
                        });
                        ui.add_space(8.);
                        ui.strong(tr("Pistas de audio e inputs","Audio and inputs"));
                        preferences::group(ui,|ui|{
                        ui.horizontal_wrapped(|ui|{ui.label(tr("Micrófono","Microphone"));
                        egui::ComboBox::from_id_salt("mic")
                            .selected_text(
                                self.mics
                                    .iter()
                                    .find(|(id, _)| c["rustMic"] == *id)
                                    .map(|(_, name)| name.as_str())
                                    .unwrap_or(tr("Predeterminado", "Default")),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut c["rustMic"],
                                    json!(""),
                                    tr("Predeterminado", "Default"),
                                );
                                for (id, n) in &self.mics {
                                    ui.selectable_value(&mut c["rustMic"], json!(id), n);
                                }
                            });
                        });
                        ui.separator();
                        preferences::row(ui,tr("Grabar inputs","Record inputs"),tr("Guarda el control y, en pantalla completa, teclas y mouse junto al clip. Podés mostrar el mapa en el visor.","Saves controller inputs and full-screen keyboard and mouse activity with the clip. Show the map in the viewer."),|ui|preferences::switch(ui,&mut c["rustInputs"]));
                        });
                        ui.add_space(8.);
                        ui.strong(tr("Sonidos de los atajos","Shortcut sounds"));
                        preferences::group(ui,|ui|{
                        ui.weak(tr("Suenan al pulsar el atajo. Si falla el guardado, vas a ver un aviso.","Sounds play on keypress. You'll see a message if saving fails."));
                        check(ui,tr("Clip", "Clip"),
                            &mut c["soundCue"],
                        );
                        check(
                            ui,
                            tr("Captura de pantalla", "Screenshot"),
                            &mut c["screenshotSound"],
                        );
                        let mut level = c["soundCueVolume"].as_f64().unwrap_or(0.5);
                        if ui
                            .add(
                                egui::Slider::new(&mut level, 0.0..=1.)
                                    .text(tr("Volumen de aviso", "Sound volume")),
                            )
                            .changed()
                        {
                            c["soundCueVolume"] = json!(level)
                        }
                        for (k, title, shot) in [
                            ("clipSoundFile", "Clip", false),
                            ("screenshotSoundFile", tr("Captura", "Capture"), true),
                        ] {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(title);
                                if ui.button(tr("Elegir sonido", "Choose sound")).clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Audio", &["wav", "mp3", "ogg", "m4a"])
                                        .pick_file()
                                    {
                                        c[k] = json!(path)
                                    }
                                }
                                if ui.button(tr("Probar", "Test")).clicked() {
                                    audio::cue(c, shot)
                                }
                                if ui.button(tr("Predeterminado", "Default")).clicked() {
                                    c[k] = J::Null
                                }
                                ui.weak(if txt(c,k).is_empty(){tr("Original","Original")}else{Path::new(txt(c,k)).file_name().and_then(|n|n.to_str()).unwrap_or_default()});
                            });
                        }
                        });
                        ui.add_space(8.);
                        ui.strong(tr("Biblioteca y arranque","Library and startup"));
                        preferences::group(ui,|ui|{
                        for (key,label) in [
                        ("screenshotCopy",tr("Copiar capturas al portapapeles","Copy screenshots to clipboard")),
                        ("hoverPlayback",tr("Reproducir al pasar el mouse","Play on hover")),
                        ("previewSound",tr("Sonido en las vistas previas","Preview audio")),
                        ("launchOnStartup",tr("Iniciar con Windows","Start with Windows")),
                        ("startMinimized",tr("Abrir en bandeja","Start minimized"))]{
                            ui.horizontal(|ui|{ui.label(label);ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|preferences::switch(ui,&mut c[key]));});
                        }
                        });
                        ui.add_space(8.);
                        ui.strong(tr("Almacenamiento","Storage"));
                        preferences::group(ui,|ui|{
                        let used: u64 = self
                            .rows
                            .iter()
                            .filter(|r| {
                                r["kind"] != "shot"
                                    && r["recording"] != true
                                    && !r["storageDir"].is_string()
                            })
                            .map(clip_bytes)
                            .sum();
                        ui.label(format!(
                            "Clips locales · {:.2} GiB",
                            used as f64 / 1073741824.
                        ));
                        check(
                            ui,
                            tr(
                                "Enviar clips antiguos a la papelera al superar el límite",
                                "Move old clips to the Recycle Bin when storage exceeds the limit",
                            ),
                            &mut c["pruneEnabled"],
                        );
                        if c["pruneEnabled"] == true {
                            let mut n = c["diskLimitGB"].as_u64().unwrap_or(50).max(1);
                            ui.add(
                                egui::DragValue::new(&mut n)
                                    .range(1..=100000)
                                    .suffix(" GiB"),
                            );
                            c["diskLimitGB"] = json!(n);
                            ui.weak(tr(
                                "Conserva grabaciones continuas, capturas y el clip más reciente.",
                                "Keeps recordings, screenshots and the newest clip.",
                            ));
                        }

                        });
                        ui.add_space(8.);
                        ui.strong(tr("Grabación continua", "Continuous recording"));
                        preferences::group(ui,|ui|{
                        field(
                            ui,
                            tr("Iniciar / detener", "Start / stop"),
                            &mut c["continuousToggleKey"],
                        );
                        field(
                            ui,
                            tr("Destacar", "Highlight"),
                            &mut c["continuousMarkerKey"],
                        );
                        ui.weak(tr(
                            "Dejá los campos vacíos para usar solo botones. Ejemplo   Ctrl+F11",
                            "Leave shortcuts blank to use buttons only. Example   Ctrl+F11",
                        ));
                        });
                        ui.add_space(10.);
                        if action(ui,tr("Guardar y aplicar","Save and apply")){if let Err(e)=self.apply(){self.notify(e.to_string())}}
                        ui.separator();
                        ui.label(format!("Clipper   {}", env!("CARGO_PKG_VERSION")));
                        if self.updater.show(ui, !pending() && self.long.is_none()) {
                            self.quit = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close)
                        }
                        ui.hyperlink_to(
                            tr("Versiones en GitHub", "GitHub releases"),
                            "https://github.com/monzabj/cliply/releases",
                        );
                        if ui
                            .add_enabled(
                                !pending() && self.long.is_none(),
                                Button::new(tr("Salir de Clipper", "Quit Clipper")),
                            )
                            .clicked()
                        {
                            self.quit = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close)
                        }
                    });
                });
        });
    }
    fn recording(&mut self, ctx: &egui::Context) {
        if self.dialog {
            egui::Window::new(tr("Grabación continua", "Continuous recording"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, vec2(0., 0.))
                .show(ctx, |ui| {
                    field(ui, tr("Nombre", "Name"), &mut self.cfg["continuousName"]);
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
                        if action(ui, tr("Iniciar grabación", "Start recording")) {
                            if let Err(e) = self.begin() {
                                self.notify(e.to_string())
                            }
                        }
                        if ui.button(tr("Cancelar", "Cancel")).clicked() {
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
#[derive(Clone, Copy, PartialEq, Debug)]
enum CardAction {
    Copy,
    Reveal,
    Trash,
}
fn show_delete(ui: &mut Ui, confirming: &mut bool) -> bool {
    let red = C::from_rgb(252, 102, 102);
    if !*confirming {
        if ui
            .button(RichText::new(tr("\u{e74d}  Borrar", " \u{e74d}  Delete")).color(red))
            .clicked()
        {
            *confirming = true;
        }
        return false;
    }
    ui.strong(tr("¿Seguro?", "Are you sure?"));
    if ui.button(tr("Cancelar", "Cancel")).clicked() {
        *confirming = false;
        return false;
    }
    ui.add(
        Button::new(RichText::new(tr("Borrar", "Delete")).color(C::WHITE))
            .fill(C::from_rgb(172, 41, 54)),
    )
    .clicked()
}
fn card_menu(resp: &egui::Response, shot: bool) -> Option<CardAction> {
    let id = resp.id.with("confirm-delete");
    let mut confirming = resp.context_menu_opened()
        && !resp.secondary_clicked()
        && resp
            .ctx
            .data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    let mut action = None;
    resp.context_menu(|ui| {
        ui.set_min_width(196.);
        ui.spacing_mut().interact_size.y = 29.;
        if confirming {
            if show_delete(ui, &mut confirming) {
                action = Some(CardAction::Trash);
                ui.close_menu();
            }
            return;
        }
        let copy = if shot {
            tr("\u{e8c8}   Copiar archivo", "\u{e8c8}   Copy file")
        } else {
            tr("\u{e8c8}   Copiar clip", "\u{e8c8}   Copy clip")
        };
        if ui.button(copy).clicked() {
            action = Some(CardAction::Copy);
        }
        if ui
            .button(tr(
                "\u{e8b7}   Abrir ubicación del archivo",
                "\u{e8b7}   Open file location",
            ))
            .clicked()
        {
            action = Some(CardAction::Reveal);
        }
        ui.separator();
        show_delete(ui, &mut confirming);
        if action.is_some() {
            ui.close_menu();
        }
    });
    resp.ctx.data_mut(|data| data.insert_temp(id, confirming));
    action
}
fn copy_clip(path: &Path) -> Result<()> {
    ensure!(path.is_file(), "El archivo ya no está disponible");
    arboard::Clipboard::new()?.set().file_list(&[path])?;
    Ok(())
}
impl App {
    fn card_action(&mut self, action: CardAction, row: J) -> Result<()> {
        self.hover = None;
        let path = file(&self.base, &row, "fileName")?;
        match action {
            CardAction::Copy => {
                copy_clip(&path)?;
                self.notify(tr("Archivo copiado", "File copied"));
            }
            CardAction::Reveal => {
                ensure!(path.is_file(), "El archivo ya no está disponible");
                reveal(&path, true)
            }
            CardAction::Trash => {
                self.selected.remove(txt(&row, "id"));
                let base = self.base.clone();
                job(self.tx.clone(), move || {
                    transfer(&base, &row, None, true)?;
                    Ok(tr("Movido a la papelera", "Moved to Recycle Bin").into())
                });
            }
        }
        Ok(())
    }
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
        .set_title(tr("Confirmar", "Confirm"))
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
            || a.bench && a.cfg["layoutTest"].is_string()
            || a.bench && a.player.as_ref().is_some_and(|p| p.needs_paint())
        {
            let _ = PostMessageW(Some(hwnd), WM_PAINT, WPARAM(0), LPARAM(0));
        }
    });
}
impl Host {
    pub fn new(cc: &eframe::CreationContext, c: J) -> Result<Self> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let app = Rc::new(RefCell::new(App::new(cc, c)?));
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
        if self.tab != 1 || self.hidden {
            self.previews = Default::default();
        }
        if self.hidden
            || self.tab != 0
            || self.player.is_some()
            || self.dialog
            || self.loading.is_some()
        {
            self.hover = None;
        }
        if self.hidden {
            if self.quit {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
            }
            if self.bench {
                if self.cfg["layoutTest"].is_string() && self.player.is_none() {
                    self.tab = txt(&self.cfg, "layoutTest").parse().unwrap_or(0);
                    self.chrome(ctx);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(24, 16))
                                .fill(C::from_rgb(14, 15, 17)),
                        )
                        .show(ctx, |ui| match self.tab {
                            1 => self.sources(ui),
                            2 => self.settings(ui),
                            _ => self.gallery(ui),
                        });
                }
                if self.player.is_some() || self.cfg["layoutTest"].is_string() {
                    self.paints += 1;
                    if self.paints == 20 && std::env::var_os("CLIPPER_TEST_SCREEN").is_some() {
                        ctx.send_viewport_cmd(
                            egui::ViewportCommand::Screenshot(Default::default()),
                        );
                    }
                    if self.paints > 20 && self.paints < 35 {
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
                    if let Some(p) = &mut self.player {
                        viewer(ctx, &self.base, p, &self.tx, &self.gpu);
                    }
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
        self.chrome(ctx);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(24, 16))
                    .fill(C::from_rgb(14, 15, 17)),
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
    let compact = ctx.screen_rect().height() < 610.;
    let card = C::from_rgb(26, 27, 29);
    if !p.full {
        let pad = if compact { 3. } else { 10. };
        let side = ((ctx.available_rect().width() - 1440.) * 0.5).max(pad);
        egui::SidePanel::left("viewer-left")
            .resizable(false)
            .exact_width(side)
            .frame(egui::Frame::new().fill(C::from_rgb(8, 9, 10)))
            .show(ctx, |_| {});
        egui::SidePanel::right("viewer-right")
            .resizable(false)
            .exact_width(side)
            .frame(egui::Frame::new().fill(C::from_rgb(8, 9, 10)))
            .show(ctx, |_| {});
        egui::TopBottomPanel::top("title")
            .frame(
                egui::Frame::new()
                    .fill(card)
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .outer_margin(egui::Margin {
                        top: pad as i8,
                        ..Default::default()
                    })
                    .corner_radius(egui::CornerRadius {
                        nw: 11,
                        ne: 11,
                        ..Default::default()
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mut name = txt(&p.row, "title").to_owned();
                    ui.add_enabled(
                        !busy,
                        egui::TextEdit::singleline(&mut name)
                            .frame(false)
                            .font(egui::FontId::proportional(17.))
                            .desired_width(
                                (txt(&p.row, "title").chars().count() as f32 * 9. + 14.)
                                    .clamp(94., ui.available_width() * 0.46),
                            ),
                    );
                    if !busy && !name.trim().is_empty() && name != txt(&p.row, "title") {
                        p.row["title"] = json!(name);
                        p.renamed = true
                    }
                    if !busy && p.renamed && ui.button(tr("Guardar título", "Save title")).clicked()
                    {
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
                    ui.weak("\u{e70f}");
                    ui.add(
                        egui::Label::new(
                            RichText::new(txt(&p.row, "fileName"))
                                .monospace()
                                .size(11.)
                                .color(C::GRAY),
                        )
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("×").clicked() {
                            close = true
                        }
                    });
                });
                if !compact {
                    ui.label(
                        RichText::new(format!(
                            "\u{e787}  {}     \u{e7f4}  {}    {}s  ·  {:.1} MB",
                            txt(&p.row, "createdAt").get(..10).unwrap_or(""),
                            txt(&p.row["source"], "name"),
                            p.dur.round(),
                            p.row["sizeBytes"].as_f64().unwrap_or(0.) / 1e6
                        ))
                        .size(12.)
                        .color(C::from_gray(151)),
                    );
                }
            });
        if !p.shot {
            egui::TopBottomPanel::top("input-choices")
                .frame(
                    egui::Frame::new()
                        .fill(C::from_rgb(20, 22, 27))
                        .inner_margin(egui::Margin::symmetric(10, 6)),
                )
                .show(ctx, |ui| {
                    if busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("Guardando…", "Saving…"));
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let has_track = p.map.track.is_object();
                            if ui
                                .add_enabled(
                                    has_track,
                                    Button::new(if p.map.show {
                                        tr("Ocultar inputs", "Hide inputs")
                                    } else {
                                        tr("Mostrar inputs", "Show inputs")
                                    }),
                                )
                                .clicked()
                            {
                                p.toggle_map()
                            }
                            if !p.shot {
                                if action(ui, tr("Guardar cambios", "Save changes")) {
                                    p.save("save", tx.clone())
                                }
                                if p.row["savedEdit"].is_object()
                                    && ui
                                        .button(tr("Restaurar original", "Restore original"))
                                        .clicked()
                                {
                                    p.save("restore", tx.clone())
                                }
                                if !p.map.show {
                                    ui.weak(if has_track {
                                        tr(
                                            "Pista disponible · oculta por defecto",
                                            "Track available · hidden by default",
                                        )
                                    } else {
                                        tr(
                                            "Este clip no tiene inputs grabados",
                                            "This clip has no recorded inputs",
                                        )
                                    });
                                }
                            }
                        });
                        if p.map.track.is_object() && p.map.show {
                            egui::ScrollArea::horizontal()
                                .id_salt("input-controls")
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let old = p.map.prefs.clone();
                                        let mut rgb = p.map.tint();
                                        let m = &mut p.map.prefs;
                                        select(
                                            ui,
                                            "tipo",
                                            &mut m["mode"],
                                            &[
                                                ("auto", tr("Automático", "Automatic")),
                                                ("pad", tr("Control", "Controller")),
                                                ("kbm", tr("Teclado", "Keyboard")),
                                            ],
                                        );
                                        if m["mode"] != "kbm" {
                                            select(
                                                ui,
                                                "estilo",
                                                &mut m["skin"],
                                                &[
                                                    ("basic", tr("Clásico", "Classic")),
                                                    ("ps", "PS5"),
                                                    ("xbox", "Xbox"),
                                                ],
                                            );
                                        }
                                        if m["mode"] != "pad" {
                                            select(
                                                ui,
                                                "teclado",
                                                &mut m["keyboard"],
                                                &[
                                                    ("compact", "WASD"),
                                                    ("gaming", tr("Ampliado", "Extended")),
                                                    ("sixty", "60%"),
                                                    ("full", tr("Completo", "Full")),
                                                ],
                                            );
                                        }
                                        if p.controllers.len() > 1 && m["mode"] != "kbm" {
                                            egui::ComboBox::from_id_salt("controller")
                                                .width(94.)
                                                .selected_text(if m["controller"] == "auto" {
                                                    tr("Control auto", "Auto pad").to_owned()
                                                } else {
                                                    format!("Pad {}", txt(m, "controller"))
                                                })
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut m["controller"],
                                                        json!("auto"),
                                                        tr("Automático", "Automatic"),
                                                    );
                                                    for id in &p.controllers {
                                                        ui.selectable_value(
                                                            &mut m["controller"],
                                                            json!(id.to_string()),
                                                            format!("Pad {id}"),
                                                        );
                                                    }
                                                });
                                        }
                                        let preset = m["preset"].clone();
                                        select(
                                            ui,
                                            "position",
                                            &mut m["preset"],
                                            &[
                                                ("left", tr("Abajo izq.", "Bottom left")),
                                                ("right", tr("Abajo der.", "Bottom right")),
                                                ("free", tr("Personalizada", "Custom")),
                                            ],
                                        );
                                        if preset != m["preset"] && m["preset"] != "free" {
                                            m["x"] =
                                                json!(if m["preset"] == "right" { 1. } else { 0. });
                                            m["y"] = json!(1.);
                                        }
                                        if compact {
                                            ui.spacing_mut().slider_width = 70.;
                                        } else {
                                            ui.label(tr("Tamaño", "Size"));
                                        }
                                        let mut scale = m["scale"].as_f64().unwrap_or(40.);
                                        if ui
                                            .add(
                                                egui::Slider::new(&mut scale, 10.0..=100.)
                                                    .suffix("%"),
                                            )
                                            .changed()
                                        {
                                            m["scale"] = json!(scale)
                                        }
                                        if !compact {
                                            ui.label(tr("Pulsación", "Highlight"));
                                        }
                                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                                            m["color"] = json!(format!(
                                                "#{:02x}{:02x}{:02x}",
                                                rgb[0], rgb[1], rgb[2]
                                            ))
                                        }
                                        if ui
                                            .button("↺")
                                            .on_hover_text(tr(
                                                "Volver al verde menta",
                                                "Reset mint color",
                                            ))
                                            .clicked()
                                        {
                                            m["color"] = json!("#8cf5b5");
                                        }
                                        if old != p.map.prefs {
                                            p.invalidate()
                                        }
                                    })
                                });
                        }
                    }
                });
        }
        if !busy {
            egui::TopBottomPanel::bottom("file-actions")
                .frame(
                    egui::Frame::new()
                        .fill(card)
                        .inner_margin(egui::Margin::symmetric(13, 7))
                        .outer_margin(egui::Margin {
                            bottom: pad as i8,
                            ..Default::default()
                        })
                        .corner_radius(egui::CornerRadius {
                            sw: 11,
                            se: 11,
                            ..Default::default()
                        }),
                )
                .show(ctx, |ui| {
                    let compact = ui.available_width() < 820.;
                    ui.horizontal_wrapped(|ui| {
                        if !p.shot {
                            if ui.button(tr("Restablecer", "Reset")).clicked() {
                                p.left = 0.;
                                p.right = p.dur;
                            }
                            ui.menu_button(
                                tr("\u{e8c6}  Guardar recorte", "\u{e8c6}  Save trim"),
                                |ui| {
                                    if ui.button(tr("Pisar este clip", "Overwrite clip")).clicked()
                                    {
                                        p.save("save", tx.clone());
                                        ui.close_menu()
                                    }
                                    if ui
                                        .button(tr("Guardar como clip nuevo", "Save as new clip"))
                                        .clicked()
                                    {
                                        p.save("new", tx.clone());
                                        ui.close_menu()
                                    }
                                },
                            );
                            ui.separator();
                        }
                        if ui
                            .button(if compact {
                                "\u{e8b7}"
                            } else {
                                tr("\u{e8b7}  Ver en la carpeta", "\u{e8b7}  Show in folder")
                            })
                            .on_hover_text(tr("Ver en la carpeta", "Show in folder"))
                            .clicked()
                        {
                            reveal(&path, true)
                        }
                        if p.shot && ui.button(tr("Copiar imagen", "Copy image")).clicked() {
                            let src = path.clone();
                            job(tx.clone(), move || {
                                let im = image::open(src)?.into_rgba8();
                                arboard::Clipboard::new()?.set_image(arboard::ImageData {
                                    width: im.width() as _,
                                    height: im.height() as _,
                                    bytes: im.as_raw().as_slice().into(),
                                })?;
                                Ok(tr("Imagen copiada", "Image copied").into())
                            });
                        }
                        if ui
                            .button(tr("\u{e8c8}  Copiar archivo", "\u{e8c8}  Copy file"))
                            .clicked()
                        {
                            let result = copy_clip(&path);
                            let _ = tx.send(
                                result
                                    .map(|_| tr("Archivo copiado", "File copied").into())
                                    .unwrap_or_else(|e| format!("Error · {e}")),
                            );
                        }
                        if ui
                            .button(if compact {
                                "\u{e896}"
                            } else {
                                tr("\u{e896}  Exportar copia", "\u{e896}  Export copy")
                            })
                            .on_hover_text(tr("Exportar copia", "Export copy"))
                            .clicked()
                        {
                            if let Some(dst) = rfd::FileDialog::new()
                                .set_file_name(txt(&p.row, "fileName"))
                                .save_file()
                            {
                                if let Err(e) = copy_new(&path, &dst) {
                                    let _ = tx.send(format!("Error · {e}"));
                                }
                            }
                        }
                        let remaining = ui.available_size_before_wrap().x;
                        let reserve = if p.confirm_delete { 230. } else { 110. };
                        if remaining > reserve + 18. {
                            ui.add_space(remaining - reserve);
                        }
                        if show_delete(ui, &mut p.confirm_delete) {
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
                });
        }
    }
    if !p.shot && !busy {
        egui::TopBottomPanel::bottom("playback").frame(egui::Frame::new().fill(card).inner_margin(egui::Margin::symmetric(10,5))).show(ctx, |ui| {
            let mut seek=None;
 ui.spacing_mut().interact_size.y=19.;
 ui.visuals_mut().selection.bg_fill=GOLD;
let (track,hit)=ui.allocate_exact_size(vec2(ui.available_width(),5.),egui::Sense::click_and_drag());
 ui.painter().rect_filled(track,0.,C::from_gray(65));
 ui.painter().rect_filled(egui::Rect::from_min_size(track.min,vec2(track.width()*(p.pos/p.dur.max(0.001)).clamp(0.,1.)as f32,track.height())),0.,GOLD);
 if let Some(m)=hit.interact_pointer_pos().filter(|_|hit.clicked()||hit.drag_stopped()){seek=Some(((m.x-track.left())/track.width()).clamp(0.,1.)as f64*p.dur);}
 ui.horizontal(|ui| {
                if ui
                    .button(if p.playing {
                        "\u{e769}"
                    } else {
                        "\u{e768}"
                    })
                    .clicked()
                    || !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space))
                {
                    p.seek(p.pos, !p.playing)
                }
                ui.label(format!("{} / {}", clock(p.pos), clock(p.dur)));
                let t=p.pos;ui.label("\u{e767}"); ui.spacing_mut().slider_width = 74.;
                if ui
                    .add(
                        egui::Slider::new(&mut p.volume, 0.0..=1.)

                            .show_value(false),
                    )
                    .changed()
                {
                    seek = Some(t)
                }
                ui.add_space((ui.available_width()-168.).max(0.));egui::ComboBox::from_id_salt("rate")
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
                    .button(if p.full {
                        "\u{e73f}"
                    } else {
                        "\u{e740}"
                    })
                    .clicked()
                {
                    p.full = !p.full;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(p.full));
                }
            });
            if !p.full {
 if let Some(t)=p.strip(ui){seek=Some(t)}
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
                egui::Frame::new().inner_margin(egui::Margin::symmetric(12,6)).corner_radius(7.).stroke(egui::Stroke::new(1.0f32,C::from_gray(48))).show(ui,|ui|{ui.set_min_width(ui.available_width());egui::ScrollArea::horizontal()
                    .id_salt("layers")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
ui.weak(tr("Capas de audio","Audio layers"));ui.spacing_mut().slider_width=110.;
                            let apps = p.row["audioApps"].clone();
                            if !p.row["mix"].is_object() {
                                p.row["mix"] = json!({})
                            }
                            let mic = p.row["micFile"].is_string();if !mic{ui.add_enabled_ui(false,|ui|{ui.label(tr("Micrófono","Microphone"));ui.add(egui::Slider::new(&mut 100.,0.0..=150.).suffix("%"));});}
                            let mix = &mut p.row["mix"];
                            let mut slider = |ui:&mut Ui,lab: &str, o: &mut J, k: &str, mute: &str| {
                                if !o.is_object() {
                                    *o = json!({})
                                }
                                let mut n = o[k].as_f64().unwrap_or(1.) * 100.;
                                let mut muted = o[mute] == true;
                                if ui
                                    .checkbox(&mut muted, lab)
                                    .on_hover_text(tr("Silenciar", "Mute"))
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
                                slider(ui,tr("Micrófono", "Microphone"), mix, "mic", "micMuted")
                            }
                            slider(ui,tr("Computadora", "Computer"), mix, "game", "gameMuted");
                            let count=items(&apps).len();if count>0{let arrow=if p.apps_open{"−"}else{"+"};ui.toggle_value(&mut p.apps_open,format!("{arrow} {count} apps"));}
 if p.apps_open{for a in items(&apps) {
                                slider(ui,
                                    txt(a, "name"),
                                    &mut mix["apps"][txt(a, "id")],
                                    "volume",
                                    "muted",
                                )
                            }}
                        })
                    });});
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
#[cfg(test)]
#[test]
fn card_right_click_dispatches_only_the_chosen_command() {
    use egui::{pos2, Event, Modifiers, PointerButton, RawInput};
    for (text, expected) in [
        ("Copiar clip", CardAction::Copy),
        ("Abrir ubicación", CardAction::Reveal),
        ("Borrar", CardAction::Trash),
    ] {
        let ctx = egui::Context::default();
        let frame = |pos: egui::Pos2, click: Option<(PointerButton, bool)>| {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some((button, pressed)) = click {
                events.push(Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            let mut result = None;
            let paint = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(900., 600.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let resp = ui.interact(
                            egui::Rect::from_min_size(pos2(20., 20.), vec2(280., 200.)),
                            ui.make_persistent_id("clip"),
                            egui::Sense::click(),
                        );
                        result = card_menu(&resp, false);
                    });
                },
            );
            let target = paint.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text().contains(text) => {
                    Some(t.pos + vec2(12., 7.))
                }
                _ => None,
            });
            (result, target)
        };
        let p = pos2(130., 140.);
        frame(p, None);
        assert_eq!(frame(p, Some((PointerButton::Secondary, true))).0, None);
        assert_eq!(frame(p, Some((PointerButton::Secondary, false))).0, None);
        let target = frame(p, None).1.expect("menu item");
        frame(target, None);
        assert_eq!(frame(target, Some((PointerButton::Primary, true))).0, None);
        let first_click = frame(target, Some((PointerButton::Primary, false))).0;
        if expected == CardAction::Trash {
            assert_eq!(first_click, None);
            let confirm = frame(target, None).1.expect("confirm button");
            frame(confirm, None);
            assert_eq!(frame(confirm, Some((PointerButton::Primary, true))).0, None);
            assert_eq!(
                frame(confirm, Some((PointerButton::Primary, false))).0,
                Some(expected)
            );
        } else {
            assert_eq!(first_click, Some(expected));
        }
    }
}

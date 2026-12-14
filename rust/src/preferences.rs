use super::*;
pub(super) fn group(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .corner_radius(12.)
        .stroke(egui::Stroke::new(1.0f32, C::from_rgb(45, 47, 51)))
        .fill(C::from_rgb(22, 23, 25))
        .inner_margin(15)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}
pub(super) fn row(ui: &mut Ui, title: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(
            vec2((w * 0.56).max(150.), 45.),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.strong(title);
                ui.label(
                    RichText::new(detail)
                        .color(C::from_rgb(149, 155, 165))
                        .size(12.),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}
pub(super) fn switch(ui: &mut Ui, v: &mut J) {
    let (r, resp) = ui.allocate_exact_size(vec2(34., 19.), egui::Sense::click());
    if resp.clicked() {
        *v = json!(*v != true)
    }
    let t = ui.ctx().animate_bool(resp.id, *v == true);
    ui.painter()
        .rect_filled(r, 10., if *v == true { GOLD } else { C::from_gray(58) });
    ui.painter().circle_filled(
        egui::pos2(r.left() + 9.5 + 15. * t, r.center().y),
        7.1,
        C::WHITE,
    );
}
impl App {
    pub(super) fn shortcuts(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong(tr("Atajos para clipear", "Clip shortcuts"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr("+  Agregar atajo", "+  Add shortcut"))
                    .clicked()
                {
                    if let Some(s) = self.session.iter().find(|s| s.config["source"].is_object()) {
                        let k = key(&s.config, "");
                        self.cfg["hotkeys"].as_array_mut().unwrap().push(k);
                    } else {
                        self.tab = 1;
                    }
                }
                if action(ui, tr("Guardar y aplicar", "Save and apply")) {
                    if let Err(e) = self.apply() {
                        self.notify(e.to_string())
                    }
                }
            });
        });
        ui.weak(tr("Las teclas fijadas recuerdan la pantalla y duración al abrir la app. La estrella elige el botón principal.","Pinned shortcuts remember the display and duration. The star selects the primary button."));
        let mut del = None;
        let mut primary = None;
        for (idx, k) in self.cfg["hotkeys"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            ui.push_id(("shortcut", idx), |ui| {
                group(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let mut name = txt(k, "accelerator").to_owned();
                        let res = ui.add(
                            egui::TextEdit::singleline(&mut name)
                                .desired_width(100.)
                                .hint_text(tr("Tecla", "Key")),
                        );
                        if res.changed() {
                            k["accelerator"] = json!(name)
                        }
                        if res.has_focus() {
                            ui.input(|input| {
                                for event in &input.events {
                                    if let egui::Event::Key {
                                        key,
                                        pressed: true,
                                        modifiers: m,
                                        ..
                                    } = event
                                    {
                                        if *key == egui::Key::Escape {
                                            res.surrender_focus();
                                            continue;
                                        }
                                        let combo = format!(
                                            "{}{}{}{}",
                                            if m.ctrl { "Ctrl+" } else { "" },
                                            if m.alt { "Alt+" } else { "" },
                                            if m.shift { "Shift+" } else { "" },
                                            key.name()
                                        );
                                        if combo.parse::<HotKey>().is_ok() {
                                            k["accelerator"] = json!(combo);
                                            res.surrender_focus()
                                        }
                                    }
                                }
                            });
                        }
                        select(
                            ui,
                            "kind",
                            &mut k["action"],
                            &[
                                ("clip", "Clip"),
                                ("shot", tr("Captura de pantalla", "Screenshot")),
                                ("shot-copy", tr("Solo copiar", "Copy only")),
                            ],
                        );
                        if k["action"] == "clip" {
                            let mut secs = k["durationSec"].as_u64().unwrap_or(30).max(1);
                            ui.add(egui::DragValue::new(&mut secs).range(1..=300).suffix(" s"));
                            k["durationSec"] = json!(secs);
                            if ui
                                .button(RichText::new("\u{e735}").color(
                                    if k["isDefault"] == true {
                                        GOLD
                                    } else {
                                        C::GRAY
                                    },
                                ))
                                .on_hover_text(tr("Principal", "Primary"))
                                .clicked()
                            {
                                primary = Some(idx)
                            }
                        }
                        if ui
                            .button("\u{e74d}")
                            .on_hover_text(tr("Quitar", "Remove"))
                            .clicked()
                        {
                            del = Some(idx)
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let cur = self
                            .session
                            .iter()
                            .find(|s| k["sessionId"] == s.config["id"]);
                        egui::ComboBox::from_id_salt("screen")
                            .selected_text(
                                cur.map(|s| txt(&s.config["source"], "name"))
                                    .unwrap_or(tr("Todas", "All")),
                            )
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(k["sessionId"].is_null(), tr("Todas", "All"))
                                    .clicked()
                                {
                                    k["sessionId"] = J::Null;
                                    k["pinned"] = json!(false);
                                    k["target"] = J::Null;
                                }
                                for s in &self.session {
                                    if s.config["source"].is_object()
                                        && ui
                                            .selectable_label(
                                                s.config["id"] == k["sessionId"],
                                                txt(&s.config["source"], "name"),
                                            )
                                            .clicked()
                                    {
                                        k["sessionId"] = s.config["id"].clone();
                                        k["target"] = s.config["source"].clone();
                                    }
                                }
                            });
                        let mut pin = k["pinned"] == true;
                        if ui
                            .add_enabled(
                                cur.is_some(),
                                egui::Checkbox::new(&mut pin, tr("Fijar pantalla", "Pin display")),
                            )
                            .changed()
                        {
                            k["pinned"] = json!(pin);
                            k["target"] = if pin {
                                cur.unwrap().config["source"].clone()
                            } else {
                                J::Null
                            };
                        }
                    });
                })
            });
        }
        let keys = self.cfg["hotkeys"].as_array_mut().unwrap();
        if let Some(p) = primary {
            for (i, k) in keys.iter_mut().enumerate() {
                k["isDefault"] = json!(i == p)
            }
        }
        if let Some(i) = del {
            keys.remove(i);
        }
        let seconds = keys
            .iter()
            .filter(|k| k["action"] == "clip")
            .filter_map(|k| k["durationSec"].as_u64())
            .max()
            .unwrap_or(30);
        ui.weak(format!(
            "{}  {seconds} s",
            tr("Duración máxima del búfer", "Maximum buffer duration")
        ));
        ui.add_space(19.);
        ui.strong(tr("Grabación", "Recording"));
        let c = &mut self.cfg;
        group(ui, |ui| {
            row(
                ui,
                tr("Códec de video", "Video codec"),
                tr(
                    "Automático usa H.264 y prioriza la GPU. VP9 usa más CPU y guarda WebM.",
                    "Auto prefers GPU H.264. VP9 uses more CPU and saves WebM.",
                ),
                |ui| {
                    if c["codec"].is_null() {
                        c["codec"] = json!("auto");
                    }
                    for (v, name) in [
                        ("vp9", "VP9"),
                        ("h264", "H.264"),
                        ("auto", tr("Automático", "Automatic")),
                    ] {
                        ui.selectable_value(&mut c["codec"], json!(v), name);
                    }
                },
            );
            ui.separator();
            row(
                ui,
                tr("Cuadros por segundo", "Frame rate"),
                tr(
                    "60 fps se ve más fluido. 30 fps reduce la carga.",
                    "60 fps is smoother. 30 fps reduces load.",
                ),
                |ui| {
                    for fps in [60, 30] {
                        ui.selectable_value(&mut c["fps"], json!(fps), fps.to_string());
                    }
                },
            );
            ui.separator();
            row(
                ui,
                tr("Calidad de video", "Video quality"),
                tr(
                    "A mayor calidad, más espacio en disco.",
                    "Higher quality takes more disk space.",
                ),
                |ui| {
                    let mut n = c["videoBitrateMbps"].as_u64().unwrap_or(12);
                    if ui
                        .add(egui::DragValue::new(&mut n).range(2..=80).suffix(" Mbps"))
                        .changed()
                    {
                        c["videoBitrateMbps"] = json!(n)
                    }
                    for rate in [20, 12, 8, 6, 4] {
                        ui.selectable_value(
                            &mut c["videoBitrateMbps"],
                            json!(rate),
                            rate.to_string(),
                        );
                    }
                },
            );
            for (key, title, desc) in [
                (
                    "captureSystemAudio",
                    tr("Audio del sistema", "System audio"),
                    tr(
                        "Grabá el sonido de la computadora junto al clip.",
                        "Record computer audio with clips.",
                    ),
                ),
                (
                    "captureAppAudio",
                    tr("Separar aplicaciones", "Separate apps"),
                    tr(
                        "Guardá pistas para las aplicaciones que suenan.",
                        "Keep tracks for apps playing audio.",
                    ),
                ),
                (
                    "captureMic",
                    tr("Micrófono", "Microphone"),
                    tr(
                        "Grabá tu voz en una pista independiente.",
                        "Record your voice separately.",
                    ),
                ),
            ] {
                ui.separator();
                row(ui, title, desc, |ui| switch(ui, &mut c[key]));
            }
        });
    }
}

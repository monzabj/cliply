use super::*;
#[derive(Default)]
pub(super) struct Previews {
    jobs: Option<Sender<J>>,
    images: Option<Receiver<(String, egui::ColorImage)>>,
    queued: HashSet<String>,
    cache: HashMap<String, egui::TextureHandle>,
}
impl Previews {
    fn poll(&mut self, ctx: &egui::Context) {
        if self.jobs.is_none() {
            let (tx, rx) = bounded::<J>(2);
            let (out, images) = bounded(3);
            self.jobs = Some(tx);
            self.images = Some(images);
            let ctx = ctx.clone();
            thread::spawn(move || {
                while let Ok(source) = rx.recv() {
                    if let Some(img) = capture::preview(&source) {
                        if out.send((txt(&source, "id").to_owned(), img)).is_err() {
                            break;
                        }
                    }
                    ctx.request_repaint();
                }
            });
        }
        if let Some(rx) = &self.images {
            for (id, image) in rx.try_iter() {
                self.cache
                    .insert(id, ctx.load_texture("source", image, Default::default()));
            }
        }
    }
}
impl App {
    pub(super) fn source_cards(&mut self, ui: &mut Ui) {
        if !self.bench {
            self.previews.poll(ui.ctx());
        }
        self.cards(ui, false);
        let n = self
            .choices
            .iter()
            .filter(|v| v["type"] == "window")
            .count();
        ui.collapsing(
            format!(
                "{} ({n})",
                tr("Capturar una ventana sola", "Capture one window")
            ),
            |ui| self.cards(ui, true),
        );
    }
    fn cards(&mut self, ui: &mut Ui, windows: bool) {
        let cols = if windows && ui.available_width() > 780. {
            3
        } else if ui.available_width() > 500. {
            2
        } else {
            1
        };
        let mut add = None;
        let sources = self
            .choices
            .iter()
            .filter(|v| (v["type"] == "window") == windows)
            .collect::<Vec<_>>();
        for chunk in sources.chunks(cols) {
            ui.columns(cols, |columns| {
                for (ui, &src) in columns.iter_mut().zip(chunk) {
                    let id = txt(src, "id");
                    let session = self
                        .session
                        .iter_mut()
                        .find(|s| capture::matches(&s.config["source"], src));
                    let active = session.as_ref().is_some_and(|s| s.wanted);
                    let border = if active { GOLD } else { C::from_gray(47) };
                    let w = ui.available_width();
                    let (r, response) =
                        ui.allocate_exact_size(vec2(w, w * 9. / 16. + 60.), egui::Sense::click());
                    if ui.is_rect_visible(r) {
                        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        p.rect_filled(r, 9., C::from_rgb(22, 23, 26));
                        let mut preview = r;
                        preview.max.y -= 60.;
                        p.rect_filled(preview, 6., C::BLACK);
                        if let Some(tex) = self.previews.cache.get(id) {
                            p.image(
                                tex.id(),
                                preview,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                if active || response.hovered() {
                                    C::WHITE
                                } else {
                                    C::from_gray(155)
                                },
                            );
                        } else if !self.previews.queued.contains(id)
                            && self
                                .previews
                                .jobs
                                .as_ref()
                                .is_some_and(|j| j.try_send(src.clone()).is_ok())
                        {
                            self.previews.queued.insert(id.into());
                        }
                        p.text(
                            preview.left_bottom() + vec2(10., 16.),
                            egui::Align2::LEFT_CENTER,
                            txt(src, "name"),
                            egui::FontId::proportional(15.),
                            C::WHITE,
                        );
                        p.text(
                            preview.left_bottom() + vec2(10., 40.),
                            egui::Align2::LEFT_CENTER,
                            if active {
                                tr("Activa · tocá para parar", "Active · click to stop")
                            } else {
                                tr("Apagada · tocá para grabar", "Off · click to record")
                            },
                            egui::FontId::proportional(13.),
                            if active { GOLD } else { C::GRAY },
                        );
                        p.rect_stroke(
                            r,
                            9.,
                            egui::Stroke::new(
                                1.0f32,
                                if response.hovered() { C::WHITE } else { border },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            && self.long.is_none()
                        {
                            if let Some(s) = session {
                                s.wanted = !active;
                            } else {
                                add = Some(src.clone());
                            }
                        }
                    }
                }
            });
            ui.add_space(8.);
        }
        if let Some(src) = add {
            let initial = self.session.iter().all(|s| !s.config["source"].is_object());
            self.add_source(&src);
            if initial {
                if let Err(err) = self.apply() {
                    if let Some(s) = self.session.last_mut() {
                        s.wanted = false;
                    }
                    self.notify(err.to_string());
                }
            } else {
                self.register();
            }
        }
    }
}

use super::*;
use egui::{pos2, Align2, FontId, Frame, Margin, Rect, Sense, Stroke, StrokeKind};
const MUTED: C = C::from_rgb(151, 155, 164);
const LINE: C = C::from_rgb(37, 39, 42);
pub fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("Fonts");
    for (key, name) in [("icons", "segmdl2.ttf"), ("body", "segoeui.ttf")] {
        if let Ok(bytes) = fs::read(dir.join(name)) {
            fonts
                .font_data
                .insert(key.into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .insert(0, key.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.style_mut(|s| {
        s.visuals.override_text_color = None;
        s.visuals.panel_fill = C::from_rgb(14, 15, 17);
        s.visuals.widgets.noninteractive.fg_stroke.color = C::from_rgb(235, 236, 238);
        s.visuals.widgets.inactive.fg_stroke.color = C::from_rgb(228, 229, 231);
        s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0f32, LINE);
        s.visuals.widgets.inactive.weak_bg_fill = C::from_rgb(24, 25, 28);
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0f32, C::from_rgb(47, 49, 52));
        for style in [
            &mut s.visuals.widgets.inactive,
            &mut s.visuals.widgets.hovered,
            &mut s.visuals.widgets.active,
            &mut s.visuals.widgets.open,
            &mut s.visuals.widgets.noninteractive,
        ] {
            style.corner_radius = 8.into();
            style.expansion = 0.;
        }
        s.visuals.widgets.hovered.weak_bg_fill = C::from_rgb(43, 46, 51);
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0f32, C::from_rgb(67, 71, 77));
        s.visuals.widgets.active.weak_bg_fill = C::from_rgb(54, 55, 59);
        s.visuals.widgets.active.fg_stroke.color = C::from_rgb(248, 249, 251);
        s.visuals.extreme_bg_color = C::from_rgb(20, 22, 25);
        s.visuals.window_corner_radius = 12.into();
        s.visuals.menu_corner_radius = 10.into();
        s.visuals.window_fill = C::from_rgb(25, 27, 30);
        s.visuals.window_stroke = Stroke::new(1.0f32, C::from_rgb(54, 57, 61));
        s.spacing.menu_margin = Margin::same(7);
        s.spacing.scroll.bar_width = 7.;
        s.spacing.scroll.floating = false;
        s.spacing.scroll.bar_inner_margin = 5.;
        s.spacing.scroll.bar_outer_margin = 1.;
        s.text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.));
        s.visuals.selection.bg_fill = C::from_rgb(36, 38, 41);
        s.visuals.slider_trailing_fill = true;
        s.spacing.interact_size.y = 28.;
        s.spacing.button_padding = vec2(9., 4.);
        s.spacing.item_spacing = vec2(8., 6.);
    });
}
fn panel(rgb: u8) -> Frame {
    Frame::new()
        .fill(C::from_rgb(rgb, rgb + 1, rgb + 3))
        .stroke(Stroke::new(1.0f32, LINE))
}
fn label(ui: &Ui, x: f32, y: f32, s: &str, size: f32, col: C) {
    ui.painter().text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s,
        FontId::proportional(size),
        col,
    );
}
impl App {
    pub(super) fn chrome(&mut self, ctx: &egui::Context) {
        let small = ctx.screen_rect().width() < 970.;
        let rail = if small { 60. } else { 208. };
        egui::SidePanel::left("navigation")
            .exact_width(rail)
            .resizable(false)
            .frame(panel(10))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                let x = r.left();
                let y = r.top();
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(x + 15., y + 15.), vec2(32., 32.)),
                    8.,
                    GOLD,
                );
                label(ui, x + 23., y + 31., "\u{e8c6}", 16., C::BLACK);
                if !small {
                    label(ui, x + 57., y + 24., "Clipper", 15., C::WHITE);
                    label(
                        ui,
                        x + 57.,
                        y + 42.,
                        concat!("v", env!("CARGO_PKG_VERSION")),
                        10.,
                        MUTED,
                    );
                }
                for (i, (icon, name)) in [
                    ("\u{e8b2}", "Clips"),
                    ("\u{e7f4}", tr("Captura", "Capture")),
                    ("\u{e713}", tr("Atajos y ajustes", "Keys and settings")),
                ]
                .iter()
                .enumerate()
                {
                    let box_ = Rect::from_min_size(
                        pos2(x + 7., y + 71. + i as f32 * 42.),
                        vec2(rail - 17., 40.),
                    );
                    let hit = ui
                        .interact(box_, ui.id().with(i), Sense::click())
                        .on_hover_text(*name);
                    if hit.clicked() {
                        self.tab = i;
                        if i == 1 {
                            self.refresh()
                        }
                        if i == 2 {
                            self.mics = audio::microphones()
                        }
                    }
                    let selected = self.tab == i;
                    let a = ctx.animate_bool(hit.id, selected || hit.hovered());
                    ui.painter().rect_filled(
                        box_,
                        8.,
                        C::from_rgba_unmultiplied(
                            33,
                            35,
                            38,
                            (a * if selected { 255. } else { 135. }) as u8,
                        ),
                    );
                    let mid = box_.center().y;
                    if selected {
                        ui.painter().rect_filled(
                            Rect::from_center_size(pos2(x + 4., mid), vec2(2., 20.)),
                            1.,
                            GOLD,
                        );
                    }
                    let color = if selected { C::WHITE } else { MUTED };
                    label(
                        ui,
                        x + 20.,
                        mid,
                        icon,
                        17.,
                        if selected { GOLD } else { color },
                    );
                    if !small {
                        label(ui, x + 49., mid, name, 14., color);
                        if i == 0 {
                            label(
                                ui,
                                x + 171.,
                                mid,
                                &self
                                    .rows
                                    .iter()
                                    .filter(|r| r["kind"] != "shot")
                                    .count()
                                    .to_string(),
                                11.,
                                MUTED,
                            );
                        }
                    }
                    if i == 2
                        && matches!(
                            self.updater,
                            update::State::Available(_) | update::State::Ready(_)
                        )
                    {
                        ui.painter()
                            .circle_filled(pos2(r.right() - 17., mid - 8.), 4., GOLD);
                    }
                }
                let enabled = self.cfg["rustInputs"] == true;
                let key = if small {
                    "\u{e765}"
                } else if enabled {
                    tr("Inputs · activados", "Inputs · on")
                } else {
                    tr("Inputs · desactivados", "Inputs · off")
                };
                if ui
                    .put(
                        Rect::from_min_size(
                            pos2(x + 13., r.bottom() - 44.),
                            vec2(if small { 32. } else { 142. }, 30.),
                        ),
                        Button::new(RichText::new(key).size(12.).color(if enabled {
                            MINT
                        } else {
                            MUTED
                        }))
                        .fill(if enabled {
                            C::from_rgb(20, 37, 32)
                        } else {
                            C::from_rgb(30, 32, 36)
                        }),
                    )
                    .clicked()
                {
                    self.tab = 2;
                    self.jump_inputs = true;
                    self.mics = audio::microphones()
                }
            });
        let armed = self.session.iter().any(|s| s.feed.is_some());
        let active = self.session.iter().any(|s| s.wanted);
        let ready = self.session.iter().any(|s| s.config["source"].is_object());
        if !self.failures.is_empty() {
            egui::TopBottomPanel::top("warning")
                .frame(
                    Frame::new()
                        .fill(C::from_rgb(39, 22, 25))
                        .inner_margin(Margin::symmetric(20, 6)),
                )
                .show(ctx, |ui| {
                    ui.label(format!(
                        "\u{e7ba}   {}  {}",
                        tr("Atajos en uso o inválidos", "Unavailable shortcuts"),
                        self.failures.join(", ")
                    ));
                });
        }
        egui::TopBottomPanel::top("capture-status")
            .exact_height(64.)
            .frame(panel(19).inner_margin(Margin::symmetric(20, 0)))
            .show(ctx, |ui| {
                let mid = ui.max_rect().center().y;
                let x = ui.max_rect().left();
                ui.painter().circle_filled(
                    pos2(x + 5., mid),
                    5.,
                    if armed { GOLD } else { C::from_gray(67) },
                );
                label(
                    ui,
                    x + 22.,
                    mid - 9.,
                    if armed {
                        tr("Grabando", "Recording")
                    } else if active {
                        tr("Esperando fuente", "Waiting for source")
                    } else {
                        tr("Listo", "Ready")
                    },
                    14.,
                    C::WHITE,
                );
                let names = self
                    .session
                    .iter()
                    .filter(|s| s.config["source"].is_object() && (!active || s.feed.is_some()))
                    .map(|s| txt(&s.config["source"], "name"))
                    .filter(|name| !name.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let desc = if !ready || names.is_empty() {
                    tr("Todavía no elegiste pantalla", "Select a screen")
                } else {
                    &names
                };
                label(
                    ui,
                    x + 22.,
                    mid + 10.,
                    &desc.chars().take(29).collect::<String>(),
                    12.,
                    MUTED,
                );
                if ui.available_width() > 735. {
                    if now() - self.game_at > 1000 {
                        self.game_at = now();
                        self.game = capture::game();
                    }
                    let game = &self.game;
                    let g: String = game.chars().take(17).collect();
                    let badge = Rect::from_min_size(
                        pos2(x + 205., mid - 15.),
                        vec2(46. + g.chars().count() as f32 * 7., 30.),
                    );
                    ui.painter().rect(
                        badge,
                        15.,
                        C::from_rgb(42, 36, 25),
                        Stroke::new(1.0f32, C::from_rgb(107, 77, 10)),
                        StrokeKind::Inside,
                    );
                    label(
                        ui,
                        badge.left() + 10.,
                        mid,
                        &format!("\u{e7fc}   {g}"),
                        12.,
                        C::WHITE,
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            active || ready,
                            Button::new(if active {
                                tr("\u{e7e8}  Parar", "\u{e7e8}  Stop")
                            } else {
                                tr("\u{e7e8}  Empezar", "\u{e7e8}  Start")
                            })
                            .min_size(vec2(86., 31.)),
                        )
                        .clicked()
                    {
                        for s in &mut self.session {
                            s.wanted = !active && s.config["source"].is_object()
                        }
                    }
                    if armed {
                        let key = items(&self.cfg["hotkeys"])
                            .iter()
                            .filter(|k| k["action"] == "clip")
                            .max_by_key(|k| k["isDefault"] == true);
                        let sec = key.and_then(|k| k["durationSec"].as_u64()).unwrap_or(30);
                        let label = format!(
                            "\u{e8c6}   {} {sec}s   {}",
                            tr("Últimos", "Last"),
                            key.map(|k| txt(k, "accelerator")).unwrap_or("")
                        );
                        if ui
                            .add_sized(
                                [145., 31.],
                                Button::new(RichText::new(label).color(C::BLACK).strong())
                                    .fill(GOLD),
                            )
                            .clicked()
                        {
                            self.quick()
                        }
                        if let Some((length, t)) = self
                            .session
                            .iter()
                            .filter_map(|s| {
                                s.feed
                                    .as_ref()
                                    .map(|f| (s.length, f.seconds().min(s.length as f64)))
                            })
                            .min_by(|a, b| (a.1 / a.0 as f64).total_cmp(&(b.1 / b.0 as f64)))
                        {
                            let (r, _) = ui.allocate_exact_size(vec2(144., 28.), Sense::hover());
                            let p = ui.painter();
                            p.text(
                                r.left_top(),
                                Align2::LEFT_TOP,
                                format!("{}s {}", t as u64, tr("en memoria", "buffered")),
                                FontId::monospace(10.),
                                MUTED,
                            );
                            p.text(
                                r.right_top(),
                                Align2::RIGHT_TOP,
                                format!("{length}s"),
                                FontId::monospace(10.),
                                MUTED,
                            );
                            for (v, c) in
                                [(1., C::from_gray(38)), ((t / length as f64) as f32, GOLD)]
                            {
                                p.rect_filled(
                                    Rect::from_min_size(
                                        r.left_bottom() - vec2(0., 7.),
                                        vec2(144. * v, 4.),
                                    ),
                                    2.,
                                    c,
                                );
                            }
                        }
                    }
                });
            });
        egui::TopBottomPanel::top("continuous")
            .exact_height(45.)
            .frame(panel(14).inner_margin(Margin::symmetric(20, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    self.continuous_bar(ui);
                    if self.long.is_none() && ui.available_width() > 560. {
                        ui.label(
                            RichText::new(tr(
                                "Grabá una sesión completa y marcá tus momentos destacados.",
                                "Record a full session and mark highlights.",
                            ))
                            .size(12.)
                            .color(MUTED),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(tr("\u{e765}  Atajos", "\u{e765}  Shortcuts"))
                            .clicked()
                        {
                            self.tab = 2;
                            self.mics = audio::microphones()
                        }
                    });
                });
            });
    }
}

// The video owns its full rectangle. Controls paint over it in fullscreen
// and picture-in-picture, and occupy a separate fixed-height strip in watch layout.
fn transport_button(ui: &mut Ui, kind: &str, tip: &str) -> bool {
    transport_button_sized(ui, kind, tip, false)
}
fn transport_button_sized(ui: &mut Ui, kind: &str, tip: &str, compact: bool) -> bool {
    let dim = if compact { 28. } else { 38. };
    let k = if compact { 0.76 } else { 1. };
    let (r, res) = ui.allocate_exact_size(vec2(dim, dim), Sense::click());
    let p = ui.painter();
    let c = r.center();
    let ink = if res.is_pointer_button_down_on() {
        ACCENT
    } else {
        WHITE
    };
    let s = Stroke::new(if compact { 1.5 } else { 1.8 }, ink);
    if res.hovered() || res.is_pointer_button_down_on() {
        p.circle_filled(
            c,
            if compact { 13.5 } else { 18. },
            Color32::from_white_alpha(27),
        );
    }
    let line = |a: Vec2, b: Vec2| {
        p.line_segment([c + a * k, c + b * k], s);
    };
    match kind {
        "play" => {
            p.add(Shape::convex_polygon(
                vec![
                    c + vec2(-6., -10.) * k,
                    c + vec2(10., 0.) * k,
                    c + vec2(-6., 10.) * k,
                ],
                ink,
                Stroke::NONE,
            ));
        }
        "pause" => {
            for x in [-4.5, 4.5] {
                p.rect_filled(
                    Rect::from_center_size(c + vec2(x * k, 0.), vec2(5. * k, 18. * k)),
                    1,
                    ink,
                );
            }
        }
        "back" | "forward" => {
            let dir = if kind == "back" { 1. } else { -1. };
            p.add(Shape::line(
                (0..=30)
                    .map(|n| {
                        let a = -2.32 + n as f32 * 0.18;
                        c + vec2(dir * a.cos(), a.sin()) * (11. * k)
                    })
                    .collect(),
                s,
            ));
            p.add(Shape::convex_polygon(
                vec![
                    c + vec2(-10. * dir, -5.) * k,
                    c + vec2(-9. * dir, -13.) * k,
                    c + vec2(-3. * dir, -7.) * k,
                ],
                ink,
                Stroke::NONE,
            ));
            p.text(
                c + vec2(0., 1. * k),
                Align2::CENTER_CENTER,
                "10",
                bold(if compact { 8.5 } else { 10. }),
                ink,
            );
        }
        "volume" | "mute" => {
            p.rect_filled(
                Rect::from_center_size(c + vec2(-8. * k, 0.), vec2(5. * k, 8. * k)),
                1,
                ink,
            );
            p.add(Shape::convex_polygon(
                vec![
                    c + vec2(-7., -4.) * k,
                    c + vec2(-1., -9.) * k,
                    c + vec2(-1., 9.) * k,
                    c + vec2(-7., 4.) * k,
                ],
                ink,
                Stroke::NONE,
            ));
            if kind == "mute" {
                line(vec2(4., -4.), vec2(11., 4.));
                line(vec2(4., 4.), vec2(11., -4.))
            } else {
                for radius in [6., 11.] {
                    p.add(Shape::line(
                        (0..=14)
                            .map(|n| {
                                let a = -0.8 + n as f32 * 0.114;
                                c + (vec2(a.cos(), a.sin()) * radius - vec2(1., 0.)) * k
                            })
                            .collect(),
                        s,
                    ));
                }
            }
        }
        "close" => {
            line(vec2(-6., -6.), vec2(6., 6.));
            line(vec2(6., -6.), vec2(-6., 6.));
        }
        _ => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let (a, b) = if kind == "expand" {
                        (10., 3.)
                    } else {
                        (3., 10.)
                    };
                    line(vec2(x * a, y * a), vec2(x * b, y * a));
                    line(vec2(x * a, y * a), vec2(x * a, y * b));
                }
            }
        }
    }
    res.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

impl App {
    fn mute(&mut self) {
        if self.prefs.volume > 0. {
            self.last_volume = self.prefs.volume;
            self.prefs.volume = 0.
        } else {
            self.prefs.volume = self.last_volume
        }
    }
    fn controls(&mut self, ui: &mut Ui, video: Rect) {
        let pip = self.extra.pip;
        let full = self.full || pip;
        let top_bar = Rect::from_min_size(video.left_top(), vec2(video.width(), 32.));
        let panel = if pip {
            video.with_min_y(video.bottom() - 48.)
        } else if full {
            video.with_min_y(video.bottom() - 62.)
        } else {
            ui.allocate_exact_size(vec2(video.width(), 78.), Sense::hover())
                .0
        };
        let visible = !full
            || Popup::is_any_open(ui.ctx())
            || self.tab().paused
            || self.frame.is_none()
            || self.seeking.is_some()
            || ui.input(|i| {
                i.pointer.time_since_last_movement() < 2.4
                    || i.pointer.any_down()
                    || i.pointer
                        .hover_pos()
                        .is_some_and(|pt| panel.contains(pt) || (pip && top_bar.contains(pt)))
                    || i.key_pressed(Key::M)
                    || i.key_pressed(Key::C)
            });
        let fade = if full {
            ui.ctx()
                .animate_bool_with_time(Id::unique("transport"), visible, 0.16)
        } else {
            1.
        };
        if self.tab().subtitle_lang.is_some()
            && let Some(caption) = crate::subtitles::active_text(
                &self.tab().subtitle_cues,
                self.seeking.unwrap_or(self.tab().pos),
            )
        {
            let bottom_y = if pip {
                video.bottom() - 10. - 42. * fade
            } else if full {
                video.bottom() - 18. - 58. * fade
            } else {
                video.bottom() - 16.
            };
            let font = if pip {
                med(12.)
            } else if full {
                bold(20.)
            } else {
                med(16.)
            };
            let max_w = (video.width() * 0.84).max(120.);
            let mut job = text::LayoutJob::simple(caption, font, WHITE, max_w);
            job.halign = Align::Center;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let pad = if pip { vec2(7., 4.) } else { vec2(12., 6.) };
            let origin = pos2(
                video.center().x - galley.rect.center().x,
                (bottom_y - pad.y - galley.rect.max.y).max(video.top() + 8. + pad.y),
            );
            let box_rect = galley.rect.translate(origin.to_vec2()).expand2(pad);
            ui.painter()
                .rect_filled(box_rect, 6, Color32::from_black_alpha(196));
            ui.painter().galley(origin, galley, WHITE);
        }
        if fade <= 0. {
            if !pip {
                ui.ctx().set_cursor_icon(CursorIcon::None);
            }
            return;
        }
        // Compact blended top header bar for frameless PiP (fades with controls).
        if pip {
            ui.scope_builder(UiBuilder::new().max_rect(top_bar), |ui| {
                ui.set_opacity(fade);
                ui.painter()
                    .rect_filled(top_bar, 0, Color32::from_black_alpha(152));
                let close_rect = Rect::from_min_size(
                    pos2(top_bar.right() - 32., top_bar.top() + 2.),
                    vec2(28., 28.),
                );
                let drag_rect = Rect::from_min_max(
                    top_bar.left_top(),
                    pos2(close_rect.left() - 4., top_bar.bottom()),
                );
                let drag = ui.interact(
                    drag_rect,
                    ui.scope_id().with("pip-drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    self.toggle_pip();
                }
                elide(
                    ui,
                    drag_rect.shrink2(vec2(10., 0.)),
                    self.tab().title(),
                    med(12.5),
                    WHITE,
                );
                ui.scope_builder(UiBuilder::new().max_rect(close_rect), |ui| {
                    if transport_button_sized(ui, "close", "Exit picture in picture   Esc", true) {
                        self.toggle_pip();
                    }
                });
            });
        }
        ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
            ui.set_opacity(fade);
            if full {
                ui.interact(panel, ui.scope_id().with("backdrop"), Sense::click());
                ui.painter().rect_filled(
                    panel,
                    0,
                    Color32::from_black_alpha(if pip { 164 } else { 174 }),
                );
                if !pip {
                    let title_rect = Rect::from_min_size(
                        video.left_top() + vec2(28., 24.),
                        vec2((video.width() - 56.).min(740.), 38.),
                    );
                    let title = self.tab().title();
                    let width = ui
                        .painter()
                        .layout_no_wrap(title.to_owned(), med(16.), WHITE)
                        .size()
                        .x
                        + 30.;
                    let title_rect =
                        title_rect.with_max_x(title_rect.left() + width.min(title_rect.width()));
                    ui.painter()
                        .rect_filled(title_rect, 11, Color32::from_black_alpha(158));
                    elide(
                        ui,
                        title_rect.shrink2(vec2(15., 0.)),
                        title,
                        med(16.),
                        WHITE,
                    );
                }
            }
            let content = panel.shrink2(if pip {
                vec2(10., 1.)
            } else if full {
                vec2(16., 0.)
            } else {
                vec2(3., 3.)
            });
            ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
                if full {
                    ui.spacing_mut().item_spacing.y = 0.;
                }
                let w = content.width();
                let len = self.tab().data.duration;
                let mut pos = self.seeking.unwrap_or(self.tab().pos);
                let (bar, drag) = ui.allocate_exact_size(
                    vec2(
                        w,
                        if pip {
                            14.
                        } else if full {
                            19.
                        } else {
                            24.
                        },
                    ),
                    Sense::click_and_drag(),
                );
                let at = |x: f32| ((x - bar.left()) / bar.width()).clamp(0., 1.) as f64 * len;
                if len > 0.
                    && (drag.dragged() || drag.clicked() || drag.drag_stopped())
                    && let Some(pt) = drag.interact_pointer_pos()
                {
                    pos = at(pt.x);
                    self.seeking = Some(pos);
                    if drag.drag_stopped() || drag.clicked() {
                        self.seeking = None;
                        self.seek(pos)
                    }
                }
                let hot = drag.hovered() || drag.dragged();
                let end = bar.left() + w * (pos / len.max(1.)).clamp(0., 1.) as f32;
                let track =
                    Rect::from_center_size(bar.center(), vec2(w, if hot { 5. } else { 3. }));
                let p = ui.painter();
                p.rect_filled(track, 3, Color32::from_white_alpha(56));
                if len > 0.
                    && self.active_owns_player()
                    && let Some(player) = &self.player
                {
                    let buffered = player.buffered();
                    if buffered > pos {
                        let buf_end = bar.left() + w * (buffered / len).clamp(0., 1.) as f32;
                        if buf_end > bar.left() {
                            p.rect_filled(
                                track.with_max_x(buf_end),
                                3,
                                Color32::from_white_alpha(120),
                            );
                        }
                    }
                }
                if end > bar.left() {
                    p.rect_filled(track.with_max_x(end), 3, ACCENT);
                }
                let chapters = crate::polish::chapters(&self.tab().data.description, len);
                for (t, _) in &chapters {
                    let x = bar.left() + w * (*t / len) as f32;
                    p.line_segment(
                        [pos2(x, track.top() - 1.), pos2(x, track.bottom() + 1.)],
                        Stroke::new(2., Color32::BLACK),
                    );
                }
                p.circle_filled(
                    pos2(end, bar.center().y),
                    if hot { if pip { 5.5 } else { 7. } } else { 4. },
                    if hot { WHITE } else { ACCENT },
                );
                if hot
                    && len > 0.
                    && let Some(pt) = ui.input(|i| i.pointer.hover_pos())
                {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    let seconds = at(pt.x);
                    if !pip
                        && let Some((_, name)) = chapters.iter().rev().find(|(t, _)| *t <= seconds)
                    {
                        let rr = Rect::from_center_size(
                            pos2(
                                pt.x.clamp(bar.left() + 125., bar.right() - 125.),
                                bar.top() - 156.,
                            ),
                            vec2(246., 26.),
                        );
                        p.rect_filled(rr, 6, Color32::from_black_alpha(230));
                        elide(ui, rr.shrink(4.), name, med(13.), WHITE);
                    }
                    let tile = (!pip || video.height() >= 220.)
                        .then(|| self.tab().data.storyboard.as_ref().map(|b| b.tile(seconds)))
                        .flatten();
                    let margin_x = if pip { 52. } else { 96. };
                    let center = pos2(
                        pt.x.clamp(bar.left() + margin_x, bar.right() - margin_x),
                        bar.top() - if pip { 18. } else { 22. },
                    );
                    if let Some((url, uv)) = tile {
                        let sz = if pip {
                            vec2(128., 72.)
                        } else {
                            vec2(176., 99.)
                        };
                        let preview =
                            Rect::from_center_size(center - vec2(0., sz.y * 0.5 + 18.), sz);
                        p.rect_filled(preview.expand(2.), 8, Color32::from_black_alpha(216));
                        if let Some(texture) = self.thumb(&url) {
                            let inset = Vec2::splat(0.5) / texture.resolution_vec2();
                            Image::from_texture(&texture)
                                .uv(uv.shrink2(inset))
                                .corner_radius(6)
                                .paint_at(ui, preview);
                        } else {
                            Spinner::new().color(WHITE).paint_at(
                                ui,
                                Rect::from_center_size(preview.center(), Vec2::splat(20.)),
                            );
                        }
                    }
                    p.rect_filled(
                        Rect::from_center_size(
                            center,
                            if pip { vec2(66., 24.) } else { vec2(84., 30.) },
                        ),
                        if pip { 6 } else { 8 },
                        Color32::from_black_alpha(230),
                    );
                    p.text(
                        center,
                        Align2::CENTER_CENTER,
                        time(seconds),
                        med(if pip { 12. } else { 14. }),
                        WHITE,
                    );
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if pip { 2. } else { 3. };
                    let paused = self.tab().paused;
                    if transport_button_sized(
                        ui,
                        if paused { "play" } else { "pause" },
                        if paused {
                            "Play   Space"
                        } else {
                            "Pause   Space"
                        },
                        pip,
                    ) {
                        self.play_pause()
                    }
                    if transport_button_sized(ui, "back", "Back 10 seconds", pip) {
                        self.skip_by(-10.)
                    }
                    if transport_button_sized(ui, "forward", "Forward 10 seconds", pip) {
                        self.skip_by(10.)
                    }
                    ui.add_space(if pip { 5. } else { 8. });
                    let font_sz = if pip { 12. } else { 14. };
                    ui.label(txt(&time(pos), font_sz, WHITE));
                    if !pip || w >= 335. {
                        ui.label(txt(&format!(" / {}", time(len)), font_sz, MUTED));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if transport_button_sized(
                            ui,
                            if full { "collapse" } else { "expand" },
                            if pip {
                                "Return to window   Esc"
                            } else if full {
                                "Exit fullscreen   Esc"
                            } else {
                                "Fullscreen   F"
                            },
                            pip,
                        ) {
                            self.toggle_full()
                        }
                        ui.add_space(if pip { 4. } else { 9. });
                        if !pip && w > 530. {
                            ui.menu_button(txt("•••", 15., WHITE), |ui| {
                                if !full {
                                    if ui
                                        .button(if self.extra.theater {
                                            "Standard view    T"
                                        } else {
                                            "Theater mode    T"
                                        })
                                        .clicked()
                                    {
                                        self.extra.theater = !self.extra.theater;
                                        ui.close();
                                    }
                                    if ui.button("Picture in picture    P").clicked() {
                                        self.toggle_pip();
                                        ui.close();
                                    }
                                }
                                ui.menu_button(format!("Speed   {}×", self.prefs.speed), |ui| {
                                    for speed in [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.] {
                                        if ui
                                            .selectable_value(
                                                &mut self.prefs.speed,
                                                speed,
                                                format!("{speed}×"),
                                            )
                                            .clicked()
                                        {
                                            ui.close();
                                        }
                                    }
                                });
                                if !chapters.is_empty() {
                                    ui.menu_button("Chapters", |ui| {
                                        ScrollArea::vertical().max_height(250.).show(ui, |ui| {
                                            for (at, name) in &chapters {
                                                if ui
                                                    .button(format!("{}   {name}", time(*at)))
                                                    .clicked()
                                                {
                                                    self.seek(*at);
                                                    ui.close();
                                                }
                                            }
                                        });
                                    });
                                }
                            })
                            .response
                            .on_hover_text("Playback options");
                        }
                        if !pip && w < 485. {
                            return;
                        }
                        if let Some(s) = &self.tab().data.streams
                            && s.quality != "local"
                        {
                            let choices = s.choices.clone();
                            let height = s.height;
                            let chosen = self.tab().resolution;
                            let mut next = chosen;
                            let label = if !pip && chosen.is_none() && w > 610. {
                                format!("Auto · {height}p")
                            } else {
                                format!("{height}p")
                            };
                            ui.add_enabled_ui(!self.tab().busy, |ui| {
                                ui.menu_button(
                                    txt(&label, if pip { 12. } else { 13. }, WHITE),
                                    |ui| {
                                        ui.set_min_width(if pip { 112. } else { 145. });
                                        ScrollArea::vertical()
                                            .max_height(if pip { 150. } else { 260. })
                                            .show(ui, |ui| {
                                                ui.with_layout(
                                                    Layout::top_down_justified(Align::Min),
                                                    |ui| {
                                                        cap(ui, "QUALITY");
                                                        if ui
                                                            .selectable_value(
                                                                &mut next, None, "Auto",
                                                            )
                                                            .clicked()
                                                        {
                                                            ui.close()
                                                        }
                                                        ui.separator();
                                                        for r in choices.iter() {
                                                            if ui
                                                                .selectable_value(
                                                                    &mut next,
                                                                    Some(r.height),
                                                                    format!("{}p", r.height),
                                                                )
                                                                .clicked()
                                                            {
                                                                ui.close()
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                    },
                                )
                                .response
                                .on_hover_text("Video quality");
                            });
                            if next != chosen {
                                self.set_quality(next)
                            }
                            ui.add_space(if pip { 2. } else { 8. });
                        }
                        if self.tab().data.streams.is_some()
                            && (!pip || (!self.tab().data.subtitles.is_empty() && w >= 355.))
                        {
                            let tracks = self.tab().data.subtitles.clone();
                            let active_lang = self.tab().subtitle_lang.clone();
                            let loading_sub = self.tab().subtitle_loading;
                            let mut next_lang = active_lang.clone();
                            let cc_label = match active_lang.as_deref() {
                                Some(code) if !pip && w > 570. => {
                                    format!("CC · {}", code.to_uppercase())
                                }
                                _ => "CC".into(),
                            };
                            let cc_color = if active_lang.is_some() {
                                ACCENT
                            } else if tracks.is_empty() {
                                MUTED
                            } else {
                                WHITE
                            };
                            ui.menu_button(
                                txt(&cc_label, if pip { 12. } else { 13. }, cc_color),
                                |ui| {
                                    ui.set_min_width(if pip { 130. } else { 170. });
                                    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                                        cap(ui, "SUBTITLES");
                                        if ui
                                            .selectable_value(&mut next_lang, None, "Off")
                                            .clicked()
                                        {
                                            ui.close();
                                        }
                                        if !tracks.is_empty() {
                                            ui.separator();
                                            for tr in &tracks {
                                                if ui
                                                    .selectable_value(
                                                        &mut next_lang,
                                                        Some(tr.lang.clone()),
                                                        &tr.label,
                                                    )
                                                    .clicked()
                                                {
                                                    ui.close();
                                                }
                                            }
                                        } else {
                                            let colors = Palette::for_ui(ui);
                                            ui.separator();
                                            ui.label(txt("No EN/TR captions", 12.5, colors.muted));
                                        }
                                        if loading_sub {
                                            let colors = Palette::for_ui(ui);
                                            ui.add_space(4.);
                                            ui.horizontal(|ui| {
                                                ui.spinner();
                                                ui.label(txt("Loading…", 12., colors.muted));
                                            });
                                        }
                                    });
                                },
                            )
                            .response
                            .on_hover_text("Subtitles (English / Turkish)   C");
                            if next_lang != active_lang {
                                self.set_subtitle(next_lang);
                            }
                            ui.add_space(if pip { 2. } else { 8. });
                        }
                        if pip {
                            if w >= 325. {
                                let muted = self.prefs.volume == 0.;
                                if transport_button_sized(
                                    ui,
                                    if muted { "mute" } else { "volume" },
                                    if muted { "Unmute   M" } else { "Mute   M" },
                                    true,
                                ) {
                                    self.mute()
                                }
                            }
                            return;
                        }
                        if w < 620. {
                            return;
                        }
                        let (r, response) = ui.allocate_exact_size(
                            vec2(if w > 590. { 100. } else { 64. }, 32.),
                            Sense::click_and_drag(),
                        );
                        if (response.dragged() || response.clicked())
                            && let Some(pt) = response.interact_pointer_pos()
                        {
                            self.prefs.volume = ((pt.x - r.left()) / r.width()).clamp(0., 1.)
                        }
                        let x = r.left() + self.prefs.volume * r.width();
                        let end = pos2(x, r.center().y);
                        let p = ui.painter();
                        p.line_segment(
                            [r.left_center(), r.right_center()],
                            Stroke::new(4., Color32::from_white_alpha(55)),
                        );
                        p.line_segment([r.left_center(), end], Stroke::new(4., WHITE));
                        p.circle_filled(end, 5., WHITE);
                        response.on_hover_text(format!("Volume {:.0}%", self.prefs.volume * 100.));
                        let muted = self.prefs.volume == 0.;
                        if transport_button(
                            ui,
                            if muted { "mute" } else { "volume" },
                            if muted { "Unmute   M" } else { "Mute   M" },
                        ) {
                            self.mute()
                        }
                    });
                });
            });
        });
    }
}

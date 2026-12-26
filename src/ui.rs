include!("controls.rs");
include!("actions.rs");
use crate::{Backdrop, api, app::App, model::*, style::*};
use eframe::egui::*;
use fastframe_ui::Input;
use std::time::{Duration, Instant};

fn heading(ui: &mut Ui, t: &str) {
    let colors = Palette::for_ui(ui);
    ui.label(
        RichText::new(t)
            .font(bold(24.))
            .extra_letter_spacing(-0.45)
            .color(colors.white),
    );
}
fn brand(ui: &mut Ui) {
    let colors = Palette::for_ui(ui);
    let (r, _) = ui.allocate_exact_size(vec2(30., 30.), Sense::hover());
    let p = ui.painter();
    let c = r.center();
    p.rect_filled(r, 9, ACCENT);
    p.add(Shape::convex_polygon(
        vec![c + vec2(-4., -7.), c + vec2(7., 0.), c + vec2(-4., 7.)],
        Color32::from_rgb(27, 32, 41),
        Stroke::NONE,
    ));
    ui.label(
        RichText::new("Ember")
            .font(bold(20.))
            .color(colors.white)
            .extra_letter_spacing(-0.6),
    );
}
fn row(ui: &mut Ui, name: &str, label: &str, selected: bool) -> (bool, bool) {
    let colors = Palette::for_ui(ui);
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click());
    let p = ui.painter();
    if selected || res.hovered() || res.is_pointer_button_down_on() {
        p.rect_filled(
            r,
            9,
            if selected || res.is_pointer_button_down_on() {
                colors.active
            } else {
                colors.hover
            },
        );
    }
    if selected || res.hovered() {
        rim(p, r, 9, selected)
    }
    if selected {
        p.rect_filled(
            Rect::from_center_size(r.left_center() + vec2(2., 0.), vec2(3., 20.)),
            2,
            ACCENT,
        );
    }
    icon(
        p,
        r.left_center() + vec2(23., 0.),
        name,
        if selected { ACCENT } else { colors.muted },
    );
    p.text(
        r.left_center() + vec2(46., 0.),
        Align2::LEFT_CENTER,
        label,
        med(15.),
        if selected { colors.white } else { colors.body },
    );
    let res = res.on_hover_cursor(CursorIcon::PointingHand);
    (res.clicked(), res.middle_clicked())
}
impl App {
    fn shortcuts(&mut self) {
        let ctx = self.ctx.clone();
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::COMMAND, Key::B) {
            self.prefs.sidebar = !self.prefs.sidebar
        }
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::T) {
            if let Some(p) = self.extra.closed.pop_back() {
                self.open(p, true)
            }
        } else if key(Modifiers::COMMAND, Key::T) {
            self.open(Page::Home, true)
        }
        if key(Modifiers::COMMAND, Key::W) {
            self.close(self.active)
        }
        if key(Modifiers::COMMAND, Key::K) || key(Modifiers::COMMAND, Key::F) {
            if self.tab().page == Page::Settings && ctx.input(|i| i.key_down(Key::F)) {
                ctx.memory_mut(|m| m.request_focus(Id::unique("settings-search")));
                return;
            }
            if self.tab().page == Page::Settings {
                self.open(Page::Search(String::new(), Filters::default()), false);
            }
            self.focus = true
        }
        if ctx.input(|i| i.pointer.button_clicked(PointerButton::Extra1))
            || key(Modifiers::ALT, Key::ArrowLeft)
        {
            self.travel(true)
        }
        if ctx.input(|i| i.pointer.button_clicked(PointerButton::Extra2))
            || key(Modifiers::ALT, Key::ArrowRight)
        {
            self.travel(false)
        }
        if self.extra.pip && key(Modifiers::NONE, Key::Escape) {
            self.toggle_pip();
        }
        if self.full && key(Modifiers::NONE, Key::Escape) {
            self.toggle_full()
        }
        if !ctx.egui_wants_keyboard_input()
            && matches!(self.tab().page, Page::Watch(_) | Page::Offline(_))
        {
            if key(Modifiers::NONE, Key::T) {
                self.extra.theater = !self.extra.theater;
            }
            if key(Modifiers::NONE, Key::P) && !self.full {
                self.toggle_pip();
            }
            if key(Modifiers::NONE, Key::M) {
                self.mute()
            }
            if key(Modifiers::NONE, Key::C) {
                self.toggle_subtitles()
            }
            if key(Modifiers::NONE, Key::Space) {
                self.play_pause()
            }
            if key(Modifiers::NONE, Key::F) {
                self.toggle_full()
            }
            if key(Modifiers::NONE, Key::ArrowLeft) {
                self.skip_by(-5.)
            }
            if key(Modifiers::NONE, Key::ArrowRight) {
                self.skip_by(5.)
            }
        }
        let mut paste = None;
        let typing = ctx.egui_wants_keyboard_input();
        ctx.input_mut(|i| {
            let shift = i.modifiers.shift;
            i.events.retain(|e| {
                if let Event::Paste(s) = e
                    && !shift
                    && (Page::parse(s).is_some() || s.starts_with("http") && !typing)
                {
                    paste = Some(s.clone());
                    return false;
                }
                true
            })
        });
        if let Some(s) = paste {
            self.paste(&s, true)
        }
    }
    fn paste(&mut self, s: &str, new: bool) {
        if let Some(p) = Page::parse(s) {
            self.open(p, new)
        } else {
            self.flash = Some(Instant::now());
            self.notify("Paste a YouTube video, channel or playlist link")
        }
    }
    fn navigation(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        let width = self.sidebar.step(
            &self.ctx,
            if self.prefs.sidebar { 232. } else { 0. },
            self.prefs.reduced,
        );
        if width < 1. {
            return;
        }
        Panel::left("navigation")
            .exact_size(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(colors.panel))
            .show(ui, |ui| {
                ui.set_clip_rect(ui.max_rect());
                ui.painter().vline(
                    ui.max_rect().right() - 0.5,
                    ui.max_rect().y_range(),
                    Stroke::new(1., colors.line),
                );
                let rect = Rect::from_min_max(
                    pos2(ui.max_rect().right() - 218., ui.max_rect().top() + 19.),
                    ui.max_rect().right_bottom() - vec2(14., 16.),
                );
                ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(9.);
                        brand(ui);
                    });
                    ui.add_space(26.);
                    let page = self.tab().page.clone();
                    for (name, p) in [
                        ("home", Page::Home),
                        ("search", Page::Search(String::new(), Filters::default())),
                        ("channels", Page::Subscriptions),
                        ("save", Page::Playlists),
                        ("download", Page::Downloads),
                        ("history", Page::History),
                    ] {
                        if p == Page::Subscriptions {
                            ui.add_space(23.);
                            ui.horizontal(|ui| {
                                ui.add_space(14.);
                                cap(ui, "LIBRARY")
                            });
                            ui.add_space(7.)
                        }
                        let selected = std::mem::discriminant(&page) == std::mem::discriminant(&p)
                            || p == Page::Playlists && matches!(page, Page::List(..));
                        let (clicked, middle) = row(ui, name, p.label(), selected);
                        if clicked || middle {
                            self.open_sidebar(p, middle);
                        }
                    }
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        let (clicked, middle) =
                            row(ui, "settings", "Settings", page == Page::Settings);
                        if clicked || middle {
                            self.open_sidebar(Page::Settings, middle);
                        }
                    });
                });
            });
    }
    fn chrome(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        Panel::top("tabs")
            .exact_size(44.)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(colors.tab_bar)
                    .inner_margin(Margin::symmetric(12, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if tool(ui, "panel", "Toggle sidebar   Ctrl+B", true) {
                        self.prefs.sidebar = !self.prefs.sidebar
                    }
                    let mut close = None;
                    let mut switch = None;
                    let mut duplicate = None;
                    let mut reorder = None;
                    let width = ((ui.available_width() - 48.) / self.tabs.len() as f32 - 5.)
                        .clamp(112., 214.);
                    ScrollArea::horizontal()
                        .max_width((ui.available_width() - 45.).max(100.))
                        .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.;
                            let start = ui.cursor().min;
                            let changed = ui.data_mut(|d| {
                                let last =
                                    d.get_temp_mut_or_default::<u64>(Id::unique("visible-tab"));
                                let new = self.tab().id;
                                std::mem::replace(last, new) != new
                            });
                            for (i, t) in self.tabs.iter().enumerate() {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
                                let hit = ui.interact(
                                    r.with_max_x(r.right() - 32.),
                                    Id::unique(("tab", t.id)),
                                    Sense::click_and_drag(),
                                );
                                let x = ui.interact(
                                    r.with_min_x(r.right() - 32.),
                                    Id::unique(("close", t.id)),
                                    Sense::click(),
                                );
                                if hit.dragged() {
                                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                                    if let Some(pos) = hit.interact_pointer_pos() {
                                        let dest =
                                            ((pos.x - start.x) / (width + 4.)).floor() as usize;
                                        reorder = Some((i, dest.min(self.tabs.len() - 1)));
                                    }
                                }
                                hit.clone().on_hover_text(t.title());
                                let active = i == self.active;
                                let bg_owner = !active
                                    && self.player.is_some()
                                    && self.player_tab_id == Some(t.id);
                                if active || hit.hovered() || x.hovered() {
                                    ui.painter().rect_filled(
                                        r,
                                        8,
                                        if active {
                                            colors.tab_active
                                        } else {
                                            colors.hover
                                        },
                                    );
                                }
                                if active {
                                    rim(ui.painter(), r, 8, true)
                                }
                                let title_left = if bg_owner { 26. } else { 13. };
                                if bg_owner {
                                    let c = pos2(r.left() + 14., r.center().y);
                                    let p = ui.painter();
                                    if !t.paused {
                                        for (dx, h) in [(-3.5, 6.), (0., 11.), (3.5, 8.)] {
                                            p.rect_filled(
                                                Rect::from_center_size(
                                                    c + vec2(dx, 0.),
                                                    vec2(2.2, h),
                                                ),
                                                1,
                                                ACCENT,
                                            );
                                        }
                                    } else {
                                        for dx in [-2.2, 2.2] {
                                            p.rect_filled(
                                                Rect::from_center_size(
                                                    c + vec2(dx, 0.),
                                                    vec2(2.2, 8.),
                                                ),
                                                1,
                                                colors.muted,
                                            );
                                        }
                                    }
                                }
                                elide(
                                    ui,
                                    Rect::from_min_max(
                                        r.min + vec2(title_left, 0.),
                                        r.max - vec2(34., 0.),
                                    ),
                                    t.title(),
                                    med(13.),
                                    if active { colors.white } else { colors.muted },
                                );
                                if x.hovered() {
                                    ui.painter()
                                        .circle_filled(x.rect.center(), 11., colors.active);
                                }
                                icon(ui.painter(), x.rect.center(), "close", colors.muted);
                                hit.context_menu(|ui| {
                                    ui.set_min_width(164.);
                                    if ui.button("Duplicate tab").clicked() {
                                        duplicate = Some(t.page.clone());
                                        ui.close()
                                    }
                                    if !t.page.url().is_empty() && ui.button("Copy link").clicked()
                                    {
                                        ui.ctx().copy_text(t.page.url());
                                        ui.close()
                                    }
                                    ui.separator();
                                    if ui.button("Close tab").clicked() {
                                        close = Some(i);
                                        ui.close()
                                    }
                                });
                                if hit.clicked() {
                                    switch = Some(i)
                                }
                                if hit.middle_clicked() || x.clicked() || x.middle_clicked() {
                                    close = Some(i)
                                }
                                if active && changed {
                                    hit.scroll_to_me(None)
                                }
                            }
                            let dx = self.indicator.step(
                                &self.ctx,
                                self.active as f32 * (width + 4.),
                                self.prefs.reduced,
                            );
                            ui.painter().rect_filled(
                                Rect::from_min_size(
                                    start + vec2(dx + 10., 32.),
                                    vec2(width - 20., 2.),
                                ),
                                1,
                                ACCENT,
                            );
                        });
                    if let Some((a, b)) = reorder
                        && a != b
                    {
                        let active = self.tab().id;
                        let t = self.tabs.remove(a);
                        self.tabs.insert(b, t);
                        self.active = self.tabs.iter().position(|t| t.id == active).unwrap();
                    }
                    if let Some(page) = duplicate {
                        self.open(page, true)
                    } else if let Some(n) = close {
                        self.close(n)
                    } else if let Some(n) = switch {
                        self.switch(n)
                    }
                    if tool(ui, "plus", "New tab   Ctrl+T", true) {
                        self.open(Page::Home, true)
                    }
                });
            });
        Panel::top("tools")
            .exact_size(56.)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(colors.toolbar)
                    .inner_margin(Margin::symmetric(16, 9)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if tool(ui, "left", "Back", !self.tab().past.is_empty()) {
                        self.travel(true)
                    }
                    if tool(ui, "right", "Forward", !self.tab().future.is_empty()) {
                        self.travel(false)
                    }
                    if tool(ui, "reload", "Refresh", true) {
                        self.load(self.tab().page.clone())
                    }
                    let w = (ui.available_width() * 0.38).clamp(120., 440.);
                    let flash = self.flash.is_some_and(|t| t.elapsed().as_millis() < 450);
                    if flash {
                        self.ctx.request_repaint_after(Duration::from_millis(460))
                    }
                    let (r, res) = ui.allocate_exact_size(vec2(w, 34.), Sense::click());
                    ui.painter().rect(
                        r,
                        8,
                        colors.tile,
                        Stroke::new(
                            1.,
                            if flash {
                                Color32::LIGHT_RED
                            } else {
                                colors.line
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    elide(
                        ui,
                        r.shrink2(vec2(10., 0.)),
                        if self.url_text.is_empty() {
                            "Paste YouTube link"
                        } else {
                            &self.url_text
                        },
                        FontId::monospace(12.),
                        colors.muted,
                    );
                    if res.clicked() {
                        res.request_focus()
                    }
                    if !flash {
                        rim(ui.painter(), r, 8, res.hovered())
                    }
                    res.context_menu(|ui| {
                        ui.set_min_width(180.);
                        if ui
                            .add_enabled(!self.url_text.is_empty(), Button::new("Copy link"))
                            .clicked()
                        {
                            ui.ctx().copy_text(self.url_text.clone());
                            ui.close()
                        }
                        for (label, new) in [("Paste and go", false), ("Paste in new tab", true)] {
                            if ui.button(label).clicked() {
                                if let Ok(s) =
                                    arboard::Clipboard::new().and_then(|mut c| c.get_text())
                                {
                                    self.paste(&s, new)
                                }
                                ui.close()
                            }
                        }
                    });
                    if res.has_focus()
                        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)))
                    {
                        self.ctx.copy_text(self.url_text.clone());
                        self.notify("Link copied")
                    }
                    res.on_hover_text("Right-click for link options");
                    if tool(ui, "paste", "Paste link in this tab", true)
                        && let Ok(s) = arboard::Clipboard::new().and_then(|mut c| c.get_text())
                    {
                        self.paste(&s, false)
                    }
                    if self.tab().page != Page::Settings {
                        ui.add_space(6.);
                        let id = Id::unique("lookup");
                        if self.focus {
                            Input::focus(&self.ctx, id);
                            self.focus = false
                        }
                        let w = ui.available_width().max(100.);
                        let resp = Input::search(&mut self.current().query)
                            .id(id)
                            .placeholder("Search YouTube")
                            .end_text("Ctrl K")
                            .width(w)
                            .show(ui);
                        if resp.submitted {
                            let q = self.tab().query.trim().to_string();
                            if !q.is_empty() {
                                self.open(
                                    Page::parse(&q).unwrap_or(Page::Search(q, Filters::default())),
                                    false,
                                )
                            }
                        }
                    }
                });
            });
    }

    // True when an edit replaced the tab's items with a fresh database query.
    fn grid(&mut self, ui: &mut Ui, items: &[Item], list: Option<i64>) -> bool {
        let colors = Palette::for_ui(ui);
        let gap = if self.prefs.compact { 12. } else { 18. };
        let cols = (((ui.available_width() + gap) / if self.prefs.compact { 216. } else { 278. })
            .floor() as usize)
            .clamp(1, 7);
        let width = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).floor();
        let h = width * 9. / 16.;
        let height = h + 109.;
        let mut open = None;
        let mut changed = false;
        let mut reorder_target: Option<usize> = None;
        let pointer_pos = ui.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
        let dragging_here = list.is_some_and(|lid| {
            self.playlist_drag
                .as_ref()
                .is_some_and(|(dlid, _, _)| *dlid == lid)
        });
        for (n, row) in items.chunks(cols).enumerate() {
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            if !ui.is_rect_visible(area) {
                continue;
            }
            for (j, i) in row.iter().enumerate() {
                let global_idx = n * cols + j;
                let pos = area.min + vec2((width + gap) * j as f32, 0.);
                let r = Rect::from_min_size(pos, vec2(width, h + 91.));
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let res = ui
                    .interact(
                        r,
                        ui.scope_id().with((n, j, &i.id)),
                        if list.is_some() {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        },
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if let Some(lid) = list
                    && res.dragged()
                {
                    let delta = ui.input(|inp| {
                        inp.pointer
                            .press_origin()
                            .zip(inp.pointer.interact_pos())
                            .map(|(a, b)| a.distance(b))
                            .unwrap_or(0.)
                    });
                    if delta > 6. && self.playlist_drag.is_none() {
                        self.playlist_drag = Some((lid, i.id.clone(), i.title.clone()));
                    }
                }
                let is_dragged = list.is_some_and(|lid| {
                    self.playlist_drag
                        .as_ref()
                        .is_some_and(|(dlid, did, _)| *dlid == lid && did == &i.id)
                });
                let p = ui.painter();
                let fade = ui.ctx().animate_bool_with_time(
                    res.id.with("hover"),
                    res.hovered(),
                    if self.prefs.reduced { 0. } else { 0.14 },
                );
                if fade > 0. || res.is_pointer_button_down_on() || is_dragged {
                    p.rect_filled(
                        r.expand(6.),
                        12,
                        if is_dragged || res.is_pointer_button_down_on() {
                            colors.active
                        } else {
                            colors.hover.gamma_multiply(fade)
                        },
                    );
                }
                if dragging_here
                    && !is_dragged
                    && let Some(pt) = pointer_pos
                    && r.expand(6.).contains(pt)
                {
                    let after = pt.x > r.center().x;
                    reorder_target = Some(if after { global_idx + 1 } else { global_idx });
                    let x = if after { r.right() + 5. } else { r.left() - 5. };
                    p.line_segment(
                        [pos2(x, r.top()), pos2(x, r.bottom())],
                        Stroke::new(3., ACCENT),
                    );
                }
                let image = Rect::from_min_size(pos, vec2(width, h));
                if i.is_playlist {
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(image.left() + 12., image.top() - 7.),
                            pos2(image.right() - 12., image.top() - 2.),
                        ),
                        4,
                        colors.line,
                    );
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(image.left() + 6., image.top() - 3.5),
                            pos2(image.right() - 6., image.top() + 2.),
                        ),
                        6,
                        colors.active,
                    );
                }
                p.rect_filled(image, 8, colors.tile);
                let tex = self.thumb(&i.thumb);
                if i.is_channel {
                    let avatar = Rect::from_center_size(image.center(), Vec2::splat(h * 0.67));
                    if let Some(t) = tex {
                        cover(ui, &t, avatar, (h * 0.34) as u8)
                    } else {
                        p.circle_filled(avatar.center(), avatar.width() / 2., colors.active);
                        p.text(
                            avatar.center(),
                            Align2::CENTER_CENTER,
                            i.title.chars().next().unwrap_or('?'),
                            bold(32.),
                            ACCENT,
                        );
                    }
                } else if let Some(t) = tex {
                    cover(ui, &t, image, 8)
                }
                rim(p, image, 8, res.hovered() || res.context_menu_opened());
                if i.progress > 0. {
                    let track = Rect::from_min_size(
                        image.left_bottom() + vec2(6., -5.),
                        vec2(width - 12., 3.),
                    );
                    p.rect_filled(track, 2, Color32::from_black_alpha(160));
                    p.rect_filled(
                        track.with_max_x(track.left() + track.width() * i.progress),
                        2,
                        ACCENT,
                    );
                }
                if !i.duration.is_empty() {
                    let badge_txt = if i.is_playlist {
                        format!("≡  {}", i.duration)
                    } else {
                        i.duration.clone()
                    };
                    let g = p.layout_no_wrap(badge_txt, med(12.), WHITE);
                    let pos = image.right_bottom() - g.size() - vec2(11., 8.);
                    p.rect_filled(
                        Rect::from_min_size(pos, g.size()).expand2(vec2(5., 3.)),
                        4,
                        Color32::from_black_alpha(205),
                    );
                    p.galley(pos, g, WHITE);
                }
                let mut job =
                    text::LayoutJob::simple(i.title.clone(), bold(15.), colors.white, width - 4.);
                job.wrap.max_rows = 2;
                job.wrap.break_anywhere = true;
                let title = ui.fonts_mut(|f| f.layout_job(job));
                let y = h + 10. + title.size().y + 6.;
                p.galley(pos + vec2(2., h + 10.), title, colors.white);
                let by = if i.is_channel { "Channel" } else { &i.channel };
                for (line, txt) in [by, &i.info].iter().filter(|t| !t.is_empty()).enumerate() {
                    elide(
                        ui,
                        Rect::from_min_size(
                            pos + vec2(2., y + line as f32 * 18.),
                            vec2(width - 4., 17.),
                        ),
                        txt,
                        reg(13.),
                        colors.muted,
                    );
                }
                res.context_menu(|ui| {
                    ui.set_min_width(185.);
                    changed |= self.item_menu(ui, i, list);
                    if ui.button("Open in new tab").clicked() {
                        open = Some((i.page(), true));
                        ui.close()
                    }
                    if ui.button("Open in this tab").clicked() {
                        open = Some((i.page(), false));
                        ui.close()
                    }
                    if !i.is_channel
                        && !i.is_playlist
                        && i.owner.starts_with("UC")
                        && ui.button("Open channel in new tab").clicked()
                    {
                        open = Some((Page::Channel(i.owner.clone(), String::new()), true));
                        ui.close()
                    }
                    ui.separator();
                    if ui.button("Copy link").clicked() {
                        ui.ctx().copy_text(i.page().url());
                        ui.close()
                    }
                    if !i.is_channel
                        && !i.is_playlist
                        && let Ok(lists) = self.db.lists()
                        && !lists.is_empty()
                    {
                        ui.menu_button("Save to playlist", |ui| {
                            for (id, name) in lists {
                                if ui.button(name).clicked() {
                                    if self.check(self.db.add(id, i)).is_some() {
                                        self.notify("Saved to playlist")
                                    }
                                    ui.close()
                                }
                            }
                        });
                    }
                });
                if res.clicked() || res.middle_clicked() {
                    open = Some((
                        i.page(),
                        res.middle_clicked() || ui.input(|a| a.modifiers.ctrl),
                    ))
                }
            }
        }
        if let Some(lid) = list
            && let Some((dlid, drag_id, drag_title)) = self.playlist_drag.clone()
            && dlid == lid
        {
            if let Some(pt) = pointer_pos {
                Area::new(Id::unique("playlist-drag-ghost"))
                    .fixed_pos(pt + vec2(14., 12.))
                    .order(Order::Tooltip)
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        Frame::NONE
                            .fill(colors.raised)
                            .stroke(Stroke::new(1.5, ACCENT))
                            .corner_radius(10)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                let hint = if let Some(idx) = reorder_target {
                                    format!("Move to position #{}", idx + 1)
                                } else {
                                    "Drag over another video to reorder".into()
                                };
                                ui.label(txt(&drag_title, 13., colors.white));
                                ui.label(txt(&hint, 11.5, ACCENT));
                            });
                    });
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.playlist_drag = None;
                if let Some(mut target_idx) = reorder_target {
                    if let Some(from) = items.iter().position(|x| x.id == drag_id)
                        && from < target_idx
                    {
                        target_idx = target_idx.saturating_sub(1);
                    }
                    self.check(self.db.reorder_playlist_item(lid, &drag_id, target_idx));
                    self.refresh_local();
                    return true;
                }
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        if changed {
            return true;
        }
        if let Some((p, new)) = open {
            self.open(p, new)
        }
        false
    }
    fn suggestions(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            cap(ui, "LAB");
            ui.add_space(5.);
            ui.label(
                RichText::new("Suggestion keywords")
                    .font(bold(17.))
                    .color(colors.white),
            );
            ui.label(txt(
                "Type a phrase and press comma or Enter. Paste a list to add several at once.",
                13.,
                colors.muted,
            ));
            ui.add_space(4.);
            let (field, add) = ui
                .horizontal(|ui| {
                    let field = ui.add(
                        TextEdit::singleline(&mut self.keyword_draft)
                            .id(Id::unique("suggestion-keywords"))
                            .hint_text("Add an interest…")
                            .desired_width((ui.available_width() - 72.).max(80.)),
                    );
                    let add = ui
                        .add_enabled(!self.keyword_draft.trim().is_empty(), Button::new("Add"))
                        .clicked();
                    (field, add)
                })
                .inner;
            let submit = add || (field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
            if submit || field.changed() {
                self.prefs.commit_keywords(&mut self.keyword_draft, submit);
                if submit {
                    field.request_focus();
                }
            }
            if !self.prefs.keywords.is_empty() {
                ui.add_space(5.);
                let mut remove = None;
                ui.label("Select a star to give an interest twice the space.");
                ui.horizontal_wrapped(|ui| {
                    for (n, keyword) in self.prefs.keywords.iter().enumerate() {
                        let boosted = self.prefs.boosted.contains(keyword);
                        if ui
                            .selectable_label(boosted, if boosted { "★" } else { "☆" })
                            .on_hover_text(format!("Boost {keyword}"))
                            .clicked()
                        {
                            if boosted {
                                self.prefs.boosted.retain(|x| x != keyword);
                            } else {
                                self.prefs.boosted.push(keyword.clone());
                            }
                        }
                        if ui
                            .add(
                                Button::new(txt(&format!("{keyword}   ×"), 14., colors.body))
                                    .corner_radius(14)
                                    .fill(colors.active)
                                    .truncate(),
                            )
                            .on_hover_text(format!("Remove {keyword}"))
                            .clicked()
                        {
                            remove = Some(n);
                        }
                    }
                });
                if let Some(n) = remove {
                    let k = self.prefs.keywords.remove(n);
                    self.prefs.boosted.retain(|x| x != &k);
                }
            }
            ui.add_space(4.);
            ui.checkbox(&mut self.prefs.hide_shorts, "Hide Shorts");
            ui.checkbox(
                &mut self.prefs.hide_watched,
                "Hide watched videos in discovery and search",
            );
            if (!self.prefs.blocked.is_empty() || !self.prefs.ignored.is_empty())
                && ui.button("Reset hidden recommendations").clicked()
            {
                self.prefs.blocked.clear();
                self.prefs.ignored.clear();
                self.invalidate_home();
            }
            let help = concat!(
                "Home searches YouTube for up to ten keywords at a time. ",
                "Refresh to rotate them. Keywords also work with history off."
            );
            ui.label(txt(help, 13., colors.muted));
        });
        ui.add_space(12.);
    }
    fn preferences(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        ui.set_max_width(680.);
        heading(ui, "Settings");
        ui.add_space(14.);
        ui.add(
            TextEdit::singleline(&mut self.extra.filter)
                .id(Id::unique("settings-search"))
                .desired_width(f32::INFINITY)
                .hint_text("Search settings…"),
        );
        ui.add_space(12.);
        let q = self.extra.filter.trim().to_lowercase();
        let show = |s: &str| s.contains(&q);
        if show(
            "suggestion keywords lab interests recommendations boost hide shorts watched blocked channels feed",
        ) {
            self.suggestions(ui);
        }
        if show(
            "appearance theme light dark acrylic wallpaper gradient blur motion solid background compact sidebar tab navigation",
        ) {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                cap(ui, "APPEARANCE");
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    ui.selectable_value(&mut self.prefs.light, false, "Dark");
                    ui.selectable_value(&mut self.prefs.light, true, "Light");
                });
                ui.add_space(4.);
                let mut mode = self.prefs.backdrop_mode().to_owned();
                let mut refresh_wp = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("Background");
                    ui.selectable_value(&mut mode, "wallpaper".into(), "Wallpaper (always on)");
                    ui.selectable_value(&mut mode, "acrylic".into(), "Window behind (Acrylic)");
                    ui.selectable_value(&mut mode, "solid".into(), "Solid");
                    if mode == "wallpaper" && ui.button("Refresh wallpaper").clicked() {
                        refresh_wp = true;
                    }
                });
                if mode != self.prefs.backdrop_mode() {
                    self.prefs.set_backdrop_mode(&mode);
                    if mode == "wallpaper" {
                        refresh_wp = true;
                    }
                }
                if refresh_wp {
                    self.refresh_wallpaper();
                }
                ui.label(txt(
                    match self.prefs.backdrop_mode() {
                        "wallpaper" => {
                            "Blurs your desktop wallpaper into a permanent glass backdrop that stays visible even when you Alt+Tab."
                        }
                        "solid" => "Uses a clean solid color with no transparency.",
                        _ => match self.backdrop {
                            Backdrop::Acrylic => {
                                "Windows acrylic blurs the apps behind Ember while focused."
                            }
                            Backdrop::Mica => "Windows Mica",
                            Backdrop::Solid => "Blur is unavailable on this display.",
                        },
                    },
                    13.,
                    colors.muted,
                ));
                ui.add_space(4.);
                ui.checkbox(&mut self.prefs.reduced, "Reduce motion");
                ui.checkbox(&mut self.prefs.compact, "Compact video grid");
                ui.checkbox(
                    &mut self.prefs.sidebar_new_tab,
                    "Open sidebar pages in a new tab while watching a video",
                );
            });
        }
        if show(
            "playback speed ambient theater automatic recovery quality audio voice dub language youtube titles region original subtitles captions cc fullscreen client resolver yt-dlp cookies browser sign in bot chrome edge firefox brave volume prepare miniplayer tray background tab always video",
        ) {
            ui.add_space(12.);
            card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            cap(ui, "PLAYBACK");
ui.checkbox(&mut self.prefs.ambient,"Ambient light around video");
ui.checkbox(
    &mut self.prefs.miniplayer,
    "Show in-app miniplayer when leaving or closing a playing video tab",
);
let mut bg_mode = if self.prefs.background_video {
    2u8
} else if self.prefs.background_audio {
    1u8
} else {
    0u8
};
ui.horizontal_wrapped(|ui| {
    ui.label("Background tabs");
    ui.selectable_value(&mut bg_mode, 0, "Stop");
    ui.selectable_value(&mut bg_mode, 1, "Audio only");
    ui.selectable_value(&mut bg_mode, 2, "Always play (video & audio)");
});
self.prefs.background_audio = bg_mode >= 1;
self.prefs.background_video = bg_mode == 2;
ui.label(txt(
    match bg_mode {
        2 => "Never pauses video or sound when you switch tabs or hide the miniplayer.",
        1 => "Keeps playing audio in background tabs while pausing video scaling to save CPU.",
        _ => "Stops playback when switching tabs unless the miniplayer stays open.",
    },
    13.,
    colors.muted,
));
ui.horizontal_wrapped(|ui|{ui.label("Speed");for speed in [0.5,0.75,1.,1.25,1.5,1.75,2.]{ui.selectable_value(&mut self.prefs.speed,speed,format!("{speed}×"));}}).response.on_hover_text("Speed changes audio pitch.");
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                ui.label("Auto quality limit");
                for (value, name) in [
                    (360, "360p"),
                    (480, "480p"),
                    (720, "720p"),
                    (1080, "1080p"),
                    (1440, "1440p"),
                    (4320, "Best"),
                ] {
                    ui.selectable_value(&mut self.prefs.quality, value, name);
                }
            });
            ui.label(txt(
                "Applies to new videos. Change quality in the player at any time.",
                13.,
                colors.muted,
            ));
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                ui.label("Audio language");
                ComboBox::from_id_salt("audio-lang")
                    .selected_text(api::audio_lang_label(&self.prefs.audio_lang))
                    .show_ui(ui, |ui| {
                        for (code, label) in api::AUDIO_LANGS {
                            ui.selectable_value(&mut self.prefs.audio_lang, code.into(), label);
                        }
                    });
            });
            ui.label(txt(
                "Always plays the video’s original voice by default. Pick a language to prefer dubbed audio when available.",
                13.,
                colors.muted,
            ));
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                ui.label("YouTube titles & region");
                ComboBox::from_id_salt("yt-lang")
                    .selected_text(api::yt_lang_label(&self.prefs.yt_lang))
                    .show_ui(ui, |ui| {
                        for (code, _, label) in api::YT_LANGS {
                            ui.selectable_value(&mut self.prefs.yt_lang, code.into(), label);
                        }
                    });
            });
            ui.label(txt(
                "Sets the language YouTube uses for video titles and channel pages so titles stay consistent instead of mixing translations.",
                13.,
                colors.muted,
            ));
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                ui.label("Browser cookies (yt-dlp)");
                ComboBox::from_id_salt("yt-cookies")
                    .selected_text(api::cookies_browser_label(&self.prefs.cookies_browser))
                    .show_ui(ui, |ui| {
                        for (code, label) in api::COOKIE_BROWSERS {
                            ui.selectable_value(
                                &mut self.prefs.cookies_browser,
                                (*code).into(),
                                *label,
                            );
                        }
                    });
            });
            ui.label(txt(
                "Optional: uses your signed-in browser session for yt-dlp downloads and fallback playback when YouTube asks to sign in. Firefox works while open; Chrome/Edge may need to be closed.",
                13.,
                colors.muted,
            ));
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                ui.label("Default subtitles");
                for (code, label) in crate::subtitles::SUBTITLE_LANGS {
                    ui.selectable_value(&mut self.prefs.subtitle_lang, code.into(), label);
                }
            });
            ui.label(txt(
                "Off by default. Switch English or Turkish captions in the player with CC or press C.",
                13.,
                colors.muted,
            ));
            ui.add_space(6.);
            ui.checkbox(
                &mut self.prefs.fallback,
                "Recover failed streams automatically",
            );
            ui.label(txt(
                "If a stream fails, Ember uses yt-dlp. With history on, it saves protected links for up to two hours to speed up resume.",
                13.,
                colors.muted,
            ));
            if self.prefs.fallback && self.prefs.remember && self.prefs.personalized {
                ui.checkbox(
                    &mut self.prefs.prepare_recent,
                    "Prepare the latest unfinished video on Home",
                )
                .on_hover_text("Check for missing links in the background. This may start yt-dlp.");
            }
            ui.collapsing("Advanced playback", |ui| {
                ui.checkbox(
                    &mut self.prefs.borderless_video,
                    "Use a borderless maximized window for fullscreen",
                )
                .on_hover_text("Avoid native fullscreen transitions that can trigger game overlays. The Windows taskbar may stay visible.");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Preferred client");
                    for c in api::CLIENTS {
                        ui.selectable_value(&mut self.prefs.client, c.into(), c);
                    }
                });
            });
        });
        }
        if show("history privacy personalized recommendations watch resume clear") {
            ui.add_space(12.);
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                cap(ui, "HISTORY & PRIVACY");
                ui.add_space(6.);
                ui.checkbox(
                    &mut self.prefs.remember,
                    "Save watch history and resume positions",
                );
                ui.checkbox(
                    &mut self.prefs.personalized,
                    "Use my watch history for Home recommendations",
                );
                let privacy = concat!(
                    "History stays on this PC. Personalized Home sends up to three ",
                    "recent video IDs to YouTube for related videos."
                );
                ui.label(txt(privacy, 13., colors.muted));
                ui.add_space(6.);
                if self.confirm_clear {
                    ui.label(
                        "Clear all history and resume positions? Playlists and subscriptions stay.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.confirm_clear = false;
                        }
                        if ui.button(txt("Clear history", 14., ACCENT)).clicked()
                            && self.check(self.db.clear_history()).is_some()
                        {
                            for tab in &mut self.tabs {
                                tab.recent.clear();
                                if tab.page == Page::History {
                                    tab.data.items.clear();
                                }
                            }
                            self.confirm_clear = false;
                            self.invalidate_home();
                            self.clear_streams();
                            self.notify("Watch history cleared");
                        }
                    });
                } else if ui.button("Clear watch history…").clicked() {
                    self.confirm_clear = true;
                }
            });
        }
        if show(
            "data usage internet bandwidth network traffic streaming downloads browsing bytes gb mb reset",
        ) {
            ui.add_space(12.);
            let snap = self.db.usage_snapshot();
            let fmt = crate::usage::format_bytes;
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                cap(ui, "DATA USAGE");
                ui.label(txt(
                    "Estimated internet data transferred by Ember (streaming packets, offline downloads, and YouTube browsing).",
                    13.,
                    colors.muted,
                ));
                ui.add_space(6.);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.;
                    for (label, totals) in [
                        ("This session", snap.session),
                        ("Today", snap.today),
                        ("All time", snap.all_time),
                    ] {
                        Frame::NONE
                            .fill(colors.tile)
                            .stroke(Stroke::new(1., colors.line))
                            .corner_radius(10)
                            .inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_min_width(145.);
                                ui.label(txt(label, 12., colors.muted));
                                ui.label(
                                    RichText::new(fmt(totals.total()))
                                        .font(bold(18.))
                                        .color(colors.white),
                                );
                                ui.add_space(2.);
                                ui.label(txt(
                                    &format!(
                                        "Stream {}  ·  Down {}  ·  Web {}",
                                        fmt(totals.stream),
                                        fmt(totals.download),
                                        fmt(totals.browse)
                                    ),
                                    11.5,
                                    colors.muted,
                                ));
                            });
                    }
                });
                let total_all = snap.all_time.total();
                if total_all > 0 {
                    ui.add_space(6.);
                    let bar_w = ui.available_width().min(520.);
                    let (bar, _) = ui.allocate_exact_size(vec2(bar_w, 7.), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(bar, 3.5, colors.tile);
                    let stream_w = bar_w * (snap.all_time.stream as f32 / total_all as f32);
                    let down_w = bar_w * (snap.all_time.download as f32 / total_all as f32);
                    let mut x = bar.left();
                    if stream_w > 0.5 {
                        p.rect_filled(
                            Rect::from_min_size(pos2(x, bar.top()), vec2(stream_w, bar.height())),
                            3.5,
                            ACCENT,
                        );
                        x += stream_w;
                    }
                    if down_w > 0.5 {
                        p.rect_filled(
                            Rect::from_min_size(pos2(x, bar.top()), vec2(down_w, bar.height())),
                            3.5,
                            Color32::from_rgb(76, 154, 255),
                        );
                        x += down_w;
                    }
                    if bar.right() - x > 0.5 {
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(x, bar.top()),
                                vec2(bar.right() - x, bar.height()),
                            ),
                            3.5,
                            colors.muted,
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(txt("■ Streaming", 11.5, ACCENT));
                        ui.label(txt("■ Downloads", 11.5, Color32::from_rgb(76, 154, 255)));
                        ui.label(txt("■ Browsing & thumbnails", 11.5, colors.muted));
                    });
                }
                ui.add_space(4.);
                if self.extra.confirm_reset_usage {
                    ui.horizontal(|ui| {
                        if ui.button(txt("Reset counters", 14., ACCENT)).clicked() {
                            if self.check(self.db.reset_usage()).is_some() {
                                self.notify("Data usage counters reset");
                            }
                            self.extra.confirm_reset_usage = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.extra.confirm_reset_usage = false;
                        }
                    });
                } else if ui.button("Reset data usage…").clicked() {
                    self.extra.confirm_reset_usage = true;
                }
            });
        }
        if show("system updates version github reset cache storage desktop tabs session restore") {
            ui.add_space(12.);
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                cap(ui, "SYSTEM");
                ui.checkbox(&mut self.prefs.restore, "Restore open tabs at startup")
                    .on_hover_text("Saves pages and searches locally, separately from history.");
                if !self.prefs.restore {
                    self.prefs.session.clear();
                }
                ui.checkbox(
                    &mut self.prefs.updates,
                    "Check GitHub for updates at startup",
                );
                ui.horizontal_wrapped(|ui| {
                    let busy = self.extra.updates.is_some() || self.extra.updating;
                    if ui
                        .add_enabled(!busy, Button::new("Check for updates"))
                        .clicked()
                    {
                        self.check_updates();
                    }
                    if let Some(release) = self.extra.available_release.clone()
                        && !self.extra.updating
                    {
                        let label = if release.has_package() {
                            format!("Install {}", release.tag)
                        } else {
                            format!("Open {}", release.tag)
                        };
                        if ui.button(txt(&label, 14., ACCENT)).clicked() {
                            self.install_update();
                        }
                    }
                    if !self.extra.status.is_empty() {
                        ui.label(&self.extra.status);
                    }
                    ui.hyperlink_to("Releases", crate::polish::RELEASES_URL);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "Images  {:.1} MB    Playback links  {} KB",
                        self.texture_bytes() as f32 / 1048576.,
                        self.db.cache_size() / 1024
                    ));
                    if ui.button("Clear cache").clicked() {
                        self.textures.clear();
                        self.clear_streams();
                        self.notify("Cache cleared");
                    }
                });
                if self.extra.reset {
                    ui.horizontal(|ui| {
                        if ui.button("Reset preferences").clicked() {
                            self.prefs = Default::default();
                            self.extra.reset = false;
                            self.keyword_draft.clear();
                        }
                        if ui.button("Cancel").clicked() {
                            self.extra.reset = false;
                        }
                    });
                } else if ui.button("Restore defaults…").clicked() {
                    self.extra.reset = true;
                }
            });
        }
        ui.add_space(14.);
        ui.horizontal_wrapped(|ui| {
            ui.label(txt(
                concat!("Ember  ", env!("CARGO_PKG_VERSION")),
                14.,
                colors.muted,
            ));
            ui.hyperlink_to(
                "Help & shortcuts",
                "https://github.com/Jisakai/Ember#readme",
            );
            ui.hyperlink_to(
                "Report an issue",
                "https://github.com/Jisakai/Ember/issues/new/choose",
            );
        });
    }
    fn channel_avatar(&mut self, ui: &mut Ui, name: &str) -> Response {
        let url = self.tab().data.avatar.clone();
        let (r, res) = ui.allocate_exact_size(Vec2::splat(36.), Sense::click());
        if let Some(texture) = self.thumb(&url) {
            cover(ui, &texture, r, 18);
        } else {
            let colors = Palette::for_ui(ui);
            ui.painter().circle_filled(r.center(), 18., colors.active);
            let initial = name.trim_start_matches('@').chars().next().unwrap_or('?');
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                initial,
                bold(16.),
                colors.white,
            );
        }
        res
    }
    fn subscribe(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        let id = self.tab().data.channel_id.clone();
        if id.is_empty() {
            return;
        }
        let name = self
            .tab()
            .data
            .video
            .as_ref()
            .map(|v| v.channel.clone())
            .unwrap_or_else(|| self.tab().title().into());
        let on = self.tab().subscribed;
        let avatar = self.tab().data.avatar.clone();
        if ui
            .button(txt(
                if on { "Subscribed" } else { "Subscribe" },
                14.,
                if on { colors.mint } else { ACCENT },
            ))
            .clicked()
        {
            self.check(self.db.toggle(&id, &name, &avatar));
            self.refresh_local()
        }
    }
    fn create_list(&mut self, ui: &mut Ui, video: Option<&Item>) {
        ui.horizontal(|ui| {
            let enter = Input::new(&mut self.name)
                .placeholder("New playlist")
                .width(200.)
                .show(ui)
                .submitted;
            if (ui.button("Create").clicked() || enter)
                && let Some(n) = self.check(self.db.create(&self.name))
            {
                if let Some(v) = video {
                    self.check(self.db.add(n, v));
                    self.save_menu = false;
                    self.notify("Saved to playlist")
                }
                self.name.clear();
                self.refresh_local();
            }
        });
    }
    fn pagination(&mut self, ui: &mut Ui) {
        let can_home_more = self.tab().page == Page::Home
            && !self.tab().data.items.is_empty()
            && !self.tab().home_exhausted;
        if self.tab().loading_more {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(txt("Loading more…", 13., Palette::for_ui(ui).muted));
            });
        } else if (!self.tab().data.more.is_empty() || can_home_more)
            && ui
                .button(
                    if self.tab().data.comments.is_empty()
                        && matches!(self.tab().page, Page::Watch(_))
                    {
                        "Show comments"
                    } else {
                        "Load more"
                    },
                )
                .clicked()
        {
            self.more()
        }
    }
    fn content(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        let page = self.tab().page.clone();
        if page == Page::Downloads {
            heading(ui, "Downloads");
            ui.add_space(10.);
            let id = self.tab().id;
            let action = self.downloads.show(ui, &self.db, |url| {
                crate::app::thumb_for(
                    id,
                    url,
                    &mut self.textures,
                    &mut self.pending,
                    &self.images,
                    &self.ctx,
                )
            });
            if let Some(action) = action {
                match action {
                    crate::downloads::DownloadAction::Play { file, playlist } => {
                        self.open_offline(file, playlist);
                    }
                    crate::downloads::DownloadAction::Notify(msg) => {
                        self.notify(msg);
                    }
                }
            }
            return;
        }
        if page == Page::Settings {
            self.preferences(ui);
            return;
        }
        if matches!(page, Page::Watch(_) | Page::Offline(_)) {
            self.watch(ui);
            return;
        }
        if page == Page::Home {
            if ui.button("Refresh recommendations").clicked() {
                self.load(Page::Home);
                return;
            }
            let recent = self.tab().recent.clone();
            if !recent.is_empty() {
                heading(ui, "Continue watching");
                ui.add_space(14.);
                self.grid(ui, &recent, None);
                ui.add_space(12.)
            }
            heading(
                ui,
                if self.tab().data.title.is_empty() {
                    "Discover"
                } else {
                    &self.tab().data.title
                },
            );
        } else if let Page::Search(ref q, mut f) = page {
            heading(ui, if q.is_empty() { "Search" } else { q });
            ui.add_space(10.);
            let prev = f;
            ui.horizontal_wrapped(|ui| {
                for (i, label) in ["All", "Videos", "Channels"].iter().enumerate() {
                    ui.selectable_value(&mut f.kind, i, *label);
                }
                for (name, sel, opts) in [
                    (
                        "Date",
                        &mut f.date,
                        &[
                            "Any date",
                            "Last hour",
                            "Today",
                            "This week",
                            "This month",
                            "This year",
                        ][..],
                    ),
                    (
                        "Duration",
                        &mut f.length,
                        &["Any duration", "Under 4 min", "4–20 min", "Over 20 min"][..],
                    ),
                    (
                        "Sort",
                        &mut f.sort,
                        &["Relevance", "Upload date", "Views", "Rating"][..],
                    ),
                ] {
                    ComboBox::from_id_salt(name)
                        .selected_text(opts[*sel])
                        .show_ui(ui, |ui| {
                            for (i, label) in opts.iter().enumerate() {
                                ui.selectable_value(sel, i, *label);
                            }
                        });
                }
            });
            if f != prev {
                self.load(Page::Search(q.clone(), f))
            }
        } else if let Page::Channel(ref id, _) = page {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 36.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let name = self.tab().title().to_string();
                    self.channel_avatar(ui, &name);
                    ui.add_sized(
                        [
                            (ui.available_width() - 125.).max(50.).min(
                                ui.painter()
                                    .layout_no_wrap(name.clone(), bold(24.), colors.white)
                                    .size()
                                    .x
                                    + 2.,
                            ),
                            36.,
                        ],
                        Label::new(RichText::new(name).font(bold(24.)).color(colors.white))
                            .truncate(),
                    );
                    self.subscribe(ui);
                },
            );
            ui.add_space(12.);
            let mut switch_tab: Option<bool> = None;
            let mut search_channel = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10., 6.);
                for (is_pl, label) in [(false, "Videos"), (true, "Playlists")] {
                    let selected = self.tab().channel_playlists == is_pl;
                    let btn = ui.add(
                        Button::new(txt(
                            label,
                            14.5,
                            if selected { colors.white } else { colors.muted },
                        ))
                        .corner_radius(10)
                        .fill(if selected {
                            colors.active
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::new(1., if selected { ACCENT } else { colors.line })),
                    );
                    if btn.clicked() && !selected {
                        switch_tab = Some(is_pl);
                    }
                }
                ui.add_space(6.);
                if Input::search(&mut self.current().local_query)
                    .placeholder("Search this channel")
                    .width(260.)
                    .show(ui)
                    .submitted
                {
                    search_channel = true;
                }
            });
            if let Some(is_pl) = switch_tab {
                self.select_channel_tab(is_pl);
            } else if search_channel {
                self.open(
                    Page::Channel(id.clone(), self.tab().local_query.clone()),
                    false,
                );
            } else if !self.tab().channel_playlists && self.tab().local_query.is_empty() {
                let chips = self.tab().sort_chips.clone();
                if !chips.is_empty() {
                    ui.add_space(8.);
                    let cur_sort = self.tab().channel_sort;
                    let mut next_sort = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8., 6.);
                        for (idx, (label, _)) in chips.iter().enumerate() {
                            let active_chip = idx == cur_sort;
                            let btn = ui.add(
                                Button::new(txt(
                                    label,
                                    13.,
                                    if active_chip {
                                        colors.white
                                    } else {
                                        colors.body
                                    },
                                ))
                                .corner_radius(14)
                                .fill(if active_chip {
                                    colors.active
                                } else {
                                    colors.tile
                                })
                                .stroke(Stroke::new(
                                    1.,
                                    if active_chip { ACCENT } else { colors.line },
                                )),
                            );
                            if btn.clicked() && !active_chip {
                                next_sort = Some(idx);
                            }
                        }
                    });
                    if let Some(idx) = next_sort {
                        self.select_channel_sort(idx);
                    }
                }
            }
        } else if matches!(page, Page::Remote(_) | Page::List(..)) {
            let title = self.tab().title().to_owned();
            let count = self
                .tab()
                .data
                .items
                .iter()
                .filter(|i| !i.is_channel && !i.is_playlist)
                .count();
            let has_more = matches!(page, Page::Remote(_)) && !self.tab().data.more.is_empty();
            let mut download_all = false;
            ui.horizontal_wrapped(|ui| {
                heading(ui, &title);
                if !self.tab().busy && count > 0 {
                    ui.add_space(10.);
                    let btn_label = if has_more {
                        format!("Download playlist offline ({count}+)")
                    } else {
                        format!("Download playlist offline ({count})")
                    };
                    if ui
                        .button(txt(&btn_label, 13.5, ACCENT))
                        .on_hover_text(
                            "Queue all videos in this playlist into a matching offline list",
                        )
                        .clicked()
                    {
                        download_all = true;
                    }
                }
            });
            if download_all {
                if let Page::Remote(ref pl_id) = page
                    && has_more
                {
                    self.download_remote_playlist(pl_id.clone(), title);
                } else {
                    let items = self.tab().data.items.clone();
                    self.download_playlist_items(&title, &items);
                }
            }
        } else {
            heading(ui, self.tab().title())
        }
        ui.add_space(18.);
        if page == Page::Playlists {
            self.create_list(ui, None);
            ui.add_space(14.);
            for (n, s) in self.tab().lists.clone() {
                let (clicked, middle) = row(ui, "save", &s, false);
                if clicked || middle {
                    self.open(Page::List(n, s), middle)
                }
            }
            return;
        }
        if self.tab().busy {
            let w = (ui.available_width() - 32.) / 3.;
            for _ in 0..2 {
                ui.horizontal(|ui| {
                    for _ in 0..3 {
                        ui.vertical(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(w, w * 0.56), Sense::hover());
                            ui.painter().rect_filled(r, 9, colors.tile);
                            for f in [0.8, 0.5] {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(w * f, 10.), Sense::hover());
                                ui.painter().rect_filled(r, 4, colors.active_line);
                            }
                        });
                    }
                });
                ui.add_space(16.);
            }
            return;
        }
        if self.tab().data.items.is_empty() && self.tab().data.error.is_empty() {
            let msg = match page {
                Page::Search(ref q, _) if q.is_empty() => "Search for videos or channels above.",
                Page::History => "Videos you watch will appear here.",
                Page::Subscriptions => "Subscribe from a video or channel to add it here.",
                Page::List(..) => "Use Save on a video to add it here.",
                _ => "No videos found.",
            };
            ui.label(txt(msg, 15., colors.muted));
        }
        let id = if let Page::List(n, _) = page {
            Some(n)
        } else {
            None
        };
        self.results_grid(ui, id);
        self.pagination(ui)
    }

    fn results_grid(&mut self, ui: &mut Ui, list: Option<i64>) {
        // Borrowing the entire feed through self while painting would require
        // cloning every string on every frame. Return it to the originating tab.
        let id = self.tab().id;
        let mut items = std::mem::take(&mut self.current().data.items);
        if matches!(self.tab().page, Page::Home | Page::Watch(_)) {
            items.retain(|i| {
                !self.prefs.ignored.contains(&i.id) && !self.prefs.blocked.contains(&i.owner)
            });
        }
        if self.grid(ui, &items, list) {
            return;
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id)
            && t.data.items.is_empty()
        {
            t.data.items = items;
        }
    }

    // Coalesce keyboard repeat and rapid skip clicks. Timeline release stays immediate.
    fn skip_by(&mut self, delta: f64) {
        if self.tab().data.streams.is_none() {
            return;
        }
        let now = Instant::now();
        let accum = match self.extra.skip_feedback {
            Some((when, prev))
                if now.duration_since(when) < Duration::from_millis(1100)
                    && prev.signum() == delta.signum() =>
            {
                prev + delta
            }
            _ => delta,
        };
        self.extra.skip_feedback = Some((now, accum));
        self.current().pos =
            (self.tab().pos + delta).clamp(0., (self.tab().data.duration - 0.25).max(0.));
        if self.active_owns_player() {
            self.player = None;
            self.player_tab_id = None;
        }
        self.waiting_for_frame = true;
        let delay = Duration::from_millis(145);
        self.extra.skip_deadline = Some(now + delay);
        self.ctx.request_repaint_after(delay);
    }
    fn seek(&mut self, t: f64) {
        self.extra.skip_deadline = None;
        if self.tab().data.streams.is_none() {
            return;
        }
        self.current().pos = t.clamp(0., (self.tab().data.duration - 0.25).max(0.));
        if self.tab().busy {
            return;
        }
        if self.active_owns_player() {
            self.player = None;
            self.player_tab_id = None;
        }
        self.start_seek()
    }
    fn play_pause(&mut self) {
        if self.tab().data.streams.is_none() {
            return;
        }
        if self.tab().pos >= self.tab().data.duration {
            self.current().pos = 0.
        }
        if !self.active_owns_player() {
            self.current().paused = false;
            if !self.tab().busy {
                self.start();
            }
            return;
        }
        self.current().paused = !self.tab().paused;
        if self.player.is_none() && !self.tab().busy {
            self.start()
        }
    }
    fn offline_playlist_panel(&mut self, ui: &mut Ui, width: f32) {
        let Some(pl) = self.tab().offline_playlist.clone() else {
            return;
        };
        let colors = Palette::for_ui(ui);
        let mut jump = None;
        let mut back = false;
        card(ui).show(ui, |ui| {
            ui.set_width((width - 28.).max(180.));
            ui.horizontal(|ui| {
                cap(ui, "OFFLINE PLAYLIST");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(txt(
                        &format!("{} / {}", pl.index + 1, pl.items.len()),
                        12.5,
                        colors.muted,
                    ));
                });
            });
            ui.add_space(2.);
            ui.add(
                Label::new(
                    RichText::new(&pl.list_name)
                        .font(bold(16.))
                        .color(colors.white),
                )
                .truncate(),
            );
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(pl.index > 0, Button::new("Prev")).clicked() {
                    jump = Some(pl.index - 1);
                }
                if ui
                    .add_enabled(pl.index + 1 < pl.items.len(), Button::new("Next"))
                    .clicked()
                {
                    jump = Some(pl.index + 1);
                }
                if ui.button("All downloads").clicked() {
                    back = true;
                }
            });
            ui.add_space(8.);
            rule(ui);
            ui.add_space(6.);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                ScrollArea::vertical()
                    .id_salt(("offline-playlist-scroll", pl.list_id))
                    .max_height(520.)
                    .show_rows(ui, 58., pl.items.len(), |ui, range| {
                        let row_w = ui.available_width().max(160.);
                        for idx in range {
                            let item = &pl.items[idx];
                            let active = idx == pl.index;
                            let (r, res) = ui.allocate_exact_size(vec2(row_w, 58.), Sense::click());
                            let p = ui.painter();
                            if active || res.hovered() {
                                p.rect_filled(
                                    r,
                                    8,
                                    if active { colors.active } else { colors.hover },
                                );
                            }
                            if active {
                                rim(p, r, 8, true);
                            }
                            p.text(
                                pos2(r.left() + 12., r.center().y),
                                Align2::CENTER_CENTER,
                                if active {
                                    "▶".into()
                                } else {
                                    format!("{}", idx + 1)
                                },
                                med(12.),
                                if active { ACCENT } else { colors.muted },
                            );
                            let thumb_r = Rect::from_min_size(
                                pos2(r.left() + 24., r.top() + 5.),
                                vec2(84., 48.),
                            );
                            p.rect_filled(thumb_r, 6, colors.tile);
                            if ui.is_rect_visible(thumb_r)
                                && let Some(tex) = self.thumb(&item.thumb_key)
                            {
                                cover(ui, &tex, thumb_r, 6);
                            } else {
                                let c = thumb_r.center();
                                p.add(Shape::convex_polygon(
                                    vec![c + vec2(-4., -6.), c + vec2(6., 0.), c + vec2(-4., 6.)],
                                    colors.muted,
                                    Stroke::NONE,
                                ));
                            }
                            if !item.duration.is_empty() {
                                let dg = ui.painter().layout_no_wrap(
                                    item.duration.clone(),
                                    med(10.),
                                    WHITE,
                                );
                                let bw = (dg.size().x + 8.).min(thumb_r.width() - 4.);
                                let badge = Rect::from_min_max(
                                    pos2(thumb_r.right() - bw - 2., thumb_r.bottom() - 15.),
                                    thumb_r.right_bottom() - vec2(2., 2.),
                                );
                                ui.painter()
                                    .rect_filled(badge, 3, Color32::from_black_alpha(196));
                                ui.painter().galley(
                                    pos2(
                                        badge.center().x - dg.size().x * 0.5,
                                        badge.center().y - dg.size().y * 0.5,
                                    ),
                                    dg,
                                    WHITE,
                                );
                            }
                            let text_x = thumb_r.right() + 9.;
                            let text_w = (r.right() - text_x - 6.).max(40.);
                            elide(
                                ui,
                                Rect::from_min_size(pos2(text_x, r.top() + 9.), vec2(text_w, 20.)),
                                &item.title,
                                med(13.5),
                                if active { colors.white } else { colors.body },
                            );
                            let sub = if !item.channel.is_empty() {
                                item.channel.as_str()
                            } else if active {
                                "Playing now"
                            } else {
                                "Offline video"
                            };
                            elide(
                                ui,
                                Rect::from_min_size(pos2(text_x, r.top() + 31.), vec2(text_w, 18.)),
                                sub,
                                reg(12.),
                                if active { ACCENT } else { colors.muted },
                            );
                            if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                jump = Some(idx);
                            }
                        }
                    });
            });
        });
        if let Some(idx) = jump {
            self.jump_offline_playlist(idx);
        } else if back {
            self.open(Page::Downloads, false);
        }
    }
    fn watch(&mut self, ui: &mut Ui) {
        if self.extra.pip {
            heading(ui, self.tab().title());
            ui.horizontal(|ui| {
                if ui.button("Return to player    P").clicked() {
                    self.toggle_pip();
                }
                if ui
                    .button(if self.tab().paused { "Play" } else { "Pause" })
                    .clicked()
                {
                    self.play_pause();
                }
                ui.label(time(self.tab().pos));
            });
            ui.add_space(16.);
            if self.tab().offline_playlist.is_some() {
                let w = ui.available_width();
                self.offline_playlist_panel(ui, w);
            } else if !self.tab().data.items.is_empty() {
                heading(ui, "Up next");
                self.results_grid(ui, None);
            }
            return;
        }
        let w = ui.available_width();
        let id = self.tab().id;
        if !self.full && !self.extra.pip && !self.extra.theater && w >= 960. {
            let side = (w * 0.27).clamp(280., 370.);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(w - side - 24.);
                    self.video(ui);
                });
                ui.add_space(8.);
                if self.tab().id == id {
                    if self.tab().offline_playlist.is_some() {
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            self.offline_playlist_panel(ui, side);
                        });
                    } else if !self.tab().data.items.is_empty() {
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            cap(ui, "UP NEXT");
                            ui.add_space(10.);
                            self.results_grid(ui, None);
                        });
                    }
                }
            });
        } else {
            self.video(ui);
            if !self.full && !self.extra.pip && self.tab().id == id {
                if self.tab().offline_playlist.is_some() {
                    ui.add_space(18.);
                    self.offline_playlist_panel(ui, w);
                } else if !self.tab().data.items.is_empty() {
                    ui.add_space(22.);
                    heading(ui, "Up next");
                    ui.add_space(14.);
                    self.results_grid(ui, None);
                }
            }
        }
    }
    fn video(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        let w = ui.available_width();
        let h = if self.full || self.extra.pip {
            ui.available_height().max(120.)
        } else {
            (w * 9. / 16.).min(
                (self.ctx.content_rect().height() - if self.extra.theater { 205. } else { 300. })
                    .max(200.),
            )
        };
        let (r, res) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        if self.extra.pip && res.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if res.hovered() {
            let dy = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if dy != 0. {
                self.prefs.volume = (self.prefs.volume + dy / 600.).clamp(0., 1.);
            }
        }
        let owns_player = self.active_owns_player();
        if self.prefs.ambient
            && !self.full
            && !self.extra.pip
            && owns_player
            && let Some(tex) = &self.extra.ambient
        {
            for n in 1..=6 {
                Image::from_texture(tex)
                    .tint(Color32::from_white_alpha(10))
                    .corner_radius(16)
                    .paint_at(ui, r.expand(n as f32 * 3.));
            }
        }
        let edge_to_edge = self.full || self.extra.pip;
        ui.painter()
            .rect_filled(r, if edge_to_edge { 0 } else { 10 }, Color32::BLACK);
        let skip_pending = self.extra.skip_deadline.is_some();
        let seek_preview = (skip_pending
            || self.seeking.is_some()
            || (self.waiting_for_frame && self.tab().data.streams.is_some()))
            && self.tab().data.error.is_empty();
        if (owns_player || seek_preview)
            && let Some(t) = self.frame.clone()
        {
            let size = t.resolution_vec2();
            let rect = Rect::from_center_size(r.center(), size * (w / size.x).min(h / size.y));
            Image::from_texture(&t).paint_at(ui, rect);
            // While scrubbing or waiting for a seeked frame, preview the target
            // storyboard tile over the frozen frame so forwarding feels immediate.
            if seek_preview
                && let Some((url, uv)) = self
                    .tab()
                    .data
                    .storyboard
                    .as_ref()
                    .map(|b| b.tile(self.seeking.unwrap_or(self.tab().pos)))
                && let Some(texture) = self.thumb(&url)
            {
                let inset = Vec2::splat(0.5) / texture.resolution_vec2();
                let tsize = texture.resolution_vec2() * uv.size();
                let prect =
                    Rect::from_center_size(r.center(), tsize * (w / tsize.x).min(h / tsize.y));
                Image::from_texture(&texture)
                    .uv(uv.shrink2(inset))
                    .corner_radius(if edge_to_edge { 0 } else { 10 })
                    .paint_at(ui, prect);
            }
            if (self.waiting_for_frame || self.tab().busy)
                && !skip_pending
                && self.seeking.is_none()
            {
                ui.painter()
                    .circle_filled(r.center(), 26., Color32::from_black_alpha(166));
                Spinner::new()
                    .color(WHITE)
                    .paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(32.)));
            }
        } else if self.tab().busy || owns_player || seek_preview {
            if self.tab().pos > 0. {
                let pos = self.tab().pos;
                if let Some(board) = &self.tab().data.storyboard {
                    let (url, uv) = board.tile(pos);
                    if let Some(texture) = self.thumb(&url) {
                        let inset = Vec2::splat(0.5) / texture.resolution_vec2();
                        let size = texture.resolution_vec2() * uv.size();
                        let rect =
                            Rect::from_center_size(r.center(), size * (w / size.x).min(h / size.y));
                        Image::from_texture(&texture)
                            .uv(uv.shrink2(inset))
                            .corner_radius(if edge_to_edge { 0 } else { 10 })
                            .tint(Color32::from_gray(92))
                            .paint_at(ui, rect);
                    }
                }
                ui.painter().text(
                    r.center() + vec2(0., 35.),
                    Align2::CENTER_CENTER,
                    format!("Resuming at {}", time(pos)),
                    med(14.),
                    WHITE,
                );
            }
            Spinner::new()
                .color(ACCENT)
                .paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(32.)));
        } else {
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                if self.tab().data.error.is_empty() {
                    "Play"
                } else {
                    "Playback unavailable"
                },
                bold(18.),
                WHITE,
            );
        }
        // YouTube-style forward/rewind visual overlay (accumulates rapid taps).
        if let Some((when, delta)) = self.extra.skip_feedback {
            let elapsed = when.elapsed().as_secs_f32();
            if elapsed < 0.78 {
                let alpha = if elapsed < 0.45 {
                    1.0
                } else {
                    (1.0 - (elapsed - 0.45) / 0.33).clamp(0.0, 1.0)
                };
                let forward = delta >= 0.;
                let compact = self.extra.pip || r.width() < 420.;
                let pill_w = if compact { 104. } else { 156. };
                let pill_h = if compact { 54. } else { 78. };
                let cx = if forward {
                    r.right() - r.width() * 0.22
                } else {
                    r.left() + r.width() * 0.22
                };
                let center = pos2(cx, r.center().y);
                let pill = Rect::from_center_size(center, vec2(pill_w, pill_h));
                let p = ui.painter();
                p.rect_filled(
                    pill,
                    pill_h * 0.5,
                    Color32::from_black_alpha((165. * alpha) as u8),
                );
                let dir = if forward { 1. } else { -1. };
                let chev_y = center.y - if compact { 9. } else { 14. };
                let chev_gap = if compact { 10. } else { 14. };
                let chev_sz = if compact { 4.5 } else { 6. };
                for step in 0..3 {
                    let phase =
                        ((elapsed * 6.5 - step as f32 * 0.45).sin() * 0.5 + 0.5).clamp(0.25, 1.0);
                    let a = (255. * alpha * phase) as u8;
                    let x = center.x + dir * ((step as f32 - 1.0) * chev_gap);
                    p.add(Shape::convex_polygon(
                        vec![
                            pos2(x - dir * chev_sz * 0.6, chev_y - chev_sz),
                            pos2(x + dir * chev_sz * 0.8, chev_y),
                            pos2(x - dir * chev_sz * 0.6, chev_y + chev_sz),
                        ],
                        Color32::from_white_alpha(a),
                        Stroke::NONE,
                    ));
                }
                let secs = delta.abs().round() as i64;
                let sign = if forward { "+" } else { "-" };
                let label = if compact {
                    format!("{sign}{secs}s")
                } else {
                    format!("{sign}{secs} seconds")
                };
                p.text(
                    pos2(center.x, center.y + if compact { 7. } else { 9. }),
                    Align2::CENTER_CENTER,
                    label,
                    bold(if compact { 12. } else { 15. }),
                    Color32::from_white_alpha((245. * alpha) as u8),
                );
                if !compact {
                    p.text(
                        pos2(center.x, center.y + 26.),
                        Align2::CENTER_CENTER,
                        time(self.tab().pos),
                        med(11.5),
                        Color32::from_white_alpha((190. * alpha) as u8),
                    );
                }
                ui.ctx().request_repaint();
            } else {
                self.extra.skip_feedback = None;
            }
        }
        if self.extra.pip {
            ui.painter().rect_stroke(
                r,
                0,
                Stroke::new(1., Color32::from_white_alpha(30)),
                StrokeKind::Inside,
            );
        } else if !self.full {
            rim(ui.painter(), r, 10, false)
        }
        res.context_menu(|ui| {
            ui.set_min_width(165.);
            if ui
                .button(if self.tab().paused { "Play" } else { "Pause" })
                .clicked()
            {
                self.play_pause();
                ui.close()
            }
            if !self.tab().page.url().is_empty() && ui.button("Copy link at current time").clicked()
            {
                ui.ctx().copy_text(format!(
                    "{}&t={}s",
                    self.tab().page.url(),
                    self.tab().pos as u64
                ));
                ui.close();
            }
            if !self.full
                && ui
                    .button(if self.extra.pip {
                        "Exit picture in picture"
                    } else {
                        "Picture in picture    P"
                    })
                    .clicked()
            {
                self.toggle_pip();
                ui.close();
            }
            if let Some(i) = self.tab().data.video.clone() {
                self.item_menu(ui, &i, None);
            }
            if !self.tab().page.url().is_empty() && ui.button("Copy video link").clicked() {
                ui.ctx().copy_text(self.tab().page.url());
                ui.close()
            }
            if ui
                .button(if self.full {
                    "Exit fullscreen"
                } else {
                    "Fullscreen"
                })
                .clicked()
            {
                self.toggle_full();
                ui.close()
            }
        });
        if res.double_clicked() {
            self.extra.click = None;
            self.toggle_full();
        } else if res.clicked() {
            self.extra.click = Some(Instant::now());
            self.ctx.request_repaint_after(Duration::from_millis(265));
        }
        self.controls(ui, r);
        if matches!(self.tab().page, Page::Offline(_)) {
            if !self.full && !self.extra.pip {
                ui.add_space(12.);
                heading(ui, self.tab().title());
                ui.add_space(6.);
                let pl = self.tab().offline_playlist.clone();
                let mut jump = None;
                let mut go_downloads = false;
                ui.horizontal_wrapped(|ui| {
                    if let Some(pl) = &pl {
                        if ui.add_enabled(pl.index > 0, Button::new("Prev")).clicked() {
                            jump = Some(pl.index - 1);
                        }
                        if ui
                            .add_enabled(pl.index + 1 < pl.items.len(), Button::new("Next"))
                            .clicked()
                        {
                            jump = Some(pl.index + 1);
                        }
                        ui.label(txt(
                            &format!("{}  ·  {} / {}", pl.list_name, pl.index + 1, pl.items.len()),
                            13.,
                            colors.muted,
                        ));
                    }
                    if ui.button("Back to Downloads").clicked() {
                        go_downloads = true;
                    }
                });
                if let Some(idx) = jump {
                    self.jump_offline_playlist(idx);
                } else if go_downloads {
                    self.open(Page::Downloads, false);
                }
            }
            return;
        }
        if self.full || self.extra.pip {
            return;
        }
        ui.add_space(15.);
        if !self.full
            && !self.tab().busy
            && !self.tab().data.error.is_empty()
            && self.tab().data.video.is_some()
            && self
                .tab()
                .data
                .streams
                .as_ref()
                .is_none_or(|s| s.quality != "yt-dlp")
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(txt(
                    "YouTube may limit playback of this stream.",
                    14.,
                    colors.body,
                ));
                if ui.button("Use yt-dlp for this video").clicked() {
                    self.resolve_once()
                }
                if !self.prefs.fallback && ui.button("Always recover automatically").clicked() {
                    self.prefs.fallback = true;
                    self.resolve_once()
                }
            });
            ui.add_space(6.);
        }
        if let Some(video) = self.tab().data.video.clone() {
            heading(ui, &video.title);
            ui.add_space(8.);
            let mut open_channel = None;
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 36.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let avatar = self.channel_avatar(ui, &video.channel);
                    let max_name = (ui.available_width() - 351.).max(60.);
                    let name = ui.add_sized(
                        [
                            max_name.min(
                                ui.painter()
                                    .layout_no_wrap(video.channel.clone(), bold(16.), colors.white)
                                    .size()
                                    .x
                                    + 2.,
                            ),
                            36.,
                        ],
                        Label::new(
                            RichText::new(&video.channel)
                                .font(bold(16.))
                                .color(colors.white),
                        )
                        .truncate()
                        .sense(Sense::click()),
                    );
                    let owner = avatar
                        .union(name)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&video.channel);
                    if owner.clicked() || owner.middle_clicked() {
                        open_channel = Some(owner.middle_clicked());
                    }
                    owner.context_menu(|ui| {
                        if ui.button("Open channel in new tab").clicked() {
                            open_channel = Some(true);
                            ui.close();
                        }
                        if ui.button("Copy channel link").clicked() {
                            ui.ctx()
                                .copy_text(Page::Channel(video.owner.clone(), String::new()).url());
                            ui.close();
                        }
                    });
                    ui.add_space(4.);
                    self.subscribe(ui);
                    if ui.button("Save to playlist").clicked() {
                        self.save_menu = !self.save_menu;
                    }
                    self.download_button(ui, &video);
                },
            );
            if let Some(new) = open_channel {
                self.open(Page::Channel(video.owner.clone(), String::new()), new);
                return;
            }
            if self.save_menu {
                card(ui).show(ui, |ui| {
                    for (n, s) in self.tab().lists.clone() {
                        if ui.button(&s).clicked() && self.check(self.db.add(n, &video)).is_some() {
                            self.notify(format!("Saved to {s}"));
                            self.save_menu = false;
                        }
                    }
                    self.create_list(ui, Some(&video))
                });
            }
            ui.add_space(10.);
            ui.collapsing("Description", |ui| {
                ui.label(&self.tab().data.description);
            });
            ui.add_space(12.);
            rule(ui);
            ui.add_space(12.);
            cap(ui, "COMMENTS");
            for (name, text) in &self.tab().data.comments {
                ui.add_space(10.);
                ui.label(txt(name, 14., colors.white));
                ui.label(text);
            }
            if !self.tab().related_error.is_empty() {
                ui.label(&self.tab().related_error);
            }
            self.pagination(ui);
        }
    }
    fn miniplayer(&mut self, p_idx: usize) {
        let Some(t) = self.tabs.get(p_idx) else {
            return;
        };
        let title = t.title().to_owned();
        let paused = t.paused;
        let pos = t.pos;
        let len = t.data.duration;
        let allow_bg = self.prefs.background_audio || self.prefs.background_video;
        let bg_video = self.prefs.background_video;
        let glass = self.prefs.backdrop_mode() != "solid";
        let light = self.prefs.light;
        let bottom_pad = if !self.extra.queue.is_empty() {
            56.
        } else {
            20.
        };
        let screen = self.ctx.content_rect();
        let max_w = (screen.width() * 0.58).clamp(300., 560.);
        let mut card_w = self.prefs.miniplayer_width.clamp(230., max_w);
        let pad = 8.;
        let vid_w = card_w - pad * 2.;
        let vid_h = (vid_w * 9. / 16.).round();
        let card_h = vid_h + 56.;
        let min_x = screen.left() + 10.;
        let min_y = screen.top() + 104.;
        let max_x = (screen.right() - card_w - 10.).max(min_x);
        let max_y = (screen.bottom() - card_h - 10.).max(min_y);
        let default_pos = pos2(
            (screen.right() - card_w - 20.).clamp(min_x, max_x),
            (screen.bottom() - card_h - bottom_pad).clamp(min_y, max_y),
        );
        let mut cur_pos = self
            .prefs
            .miniplayer_pos
            .map(|[x, y]| pos2(x.clamp(min_x, max_x), y.clamp(min_y, max_y)))
            .unwrap_or(default_pos);
        let frame = self.frame.clone();
        let mut switch_back = false;
        let mut toggle_pause = false;
        let mut minimize_audio = false;
        let mut close_player = false;
        let mut reset_layout = false;
        let mut move_delta = Vec2::ZERO;
        let mut resize_nw = Vec2::ZERO;
        let mut resize_se = Vec2::ZERO;
        Area::new(Id::unique("miniplayer"))
            .fixed_pos(cur_pos)
            .order(Order::Foreground)
            .show(&self.ctx, |ui| {
                let colors = Palette::for_ui(ui);
                let fill = if glass {
                    let [r, g, b, _] = colors.raised.to_srgba_unmultiplied();
                    Color32::from_rgba_unmultiplied(r, g, b, if light { 232 } else { 222 })
                } else {
                    colors.raised
                };
                let card_rect = Rect::from_min_size(cur_pos, vec2(card_w, card_h));
                let shadow_alpha = if light { 24 } else { 72 };
                ui.painter().rect_filled(
                    card_rect.expand(4.).translate(vec2(0., 4.)),
                    15,
                    Color32::from_black_alpha(shadow_alpha / 2),
                );
                ui.painter().rect_filled(
                    card_rect.expand(1.5).translate(vec2(0., 2.)),
                    13,
                    Color32::from_black_alpha(shadow_alpha),
                );
                let frame_resp = Frame::NONE
                    .fill(fill)
                    .inner_margin(pad as i8)
                    .stroke(Stroke::new(
                        1.,
                        if !paused {
                            Color32::from_rgba_unmultiplied(
                                ACCENT.r(),
                                ACCENT.g(),
                                ACCENT.b(),
                                if light { 90 } else { 115 },
                            )
                        } else {
                            colors.line
                        },
                    ))
                    .corner_radius(12)
                    .show(ui, |ui| {
                        ui.set_width(vid_w);
                        ui.spacing_mut().item_spacing = vec2(6., 6.);
                        let (vid_r, vid_res) =
                            ui.allocate_exact_size(vec2(vid_w, vid_h), Sense::click_and_drag());
                        ui.painter().rect_filled(vid_r, 8, Color32::BLACK);
                        if let Some(tex) = &frame {
                            cover(ui, tex, vid_r, 8);
                        } else {
                            Spinner::new().color(ACCENT).paint_at(
                                ui,
                                Rect::from_center_size(vid_r.center(), Vec2::splat(26.)),
                            );
                        }
                        if vid_res.dragged() {
                            move_delta += vid_res.drag_delta();
                            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                        } else if vid_res.hovered() {
                            ui.painter()
                                .rect_filled(vid_r, 8, Color32::from_black_alpha(64));
                            let pill = Rect::from_center_size(vid_r.center(), vec2(126., 28.));
                            ui.painter()
                                .rect_filled(pill, 14, Color32::from_black_alpha(196));
                            ui.painter().text(
                                pill.center(),
                                Align2::CENTER_CENTER,
                                "Return to video",
                                med(12.5),
                                WHITE,
                            );
                        }
                        if len > 0. {
                            let track = Rect::from_min_size(
                                vid_r.left_bottom() + vec2(6., -5.),
                                vec2(vid_r.width() - 12., 3.),
                            );
                            let frac = (pos / len).clamp(0., 1.) as f32;
                            ui.painter()
                                .rect_filled(track, 2, Color32::from_black_alpha(165));
                            if frac > 0. {
                                ui.painter().rect_filled(
                                    track.with_max_x(track.left() + track.width() * frac),
                                    2,
                                    ACCENT,
                                );
                            }
                        }
                        rim(ui.painter(), vid_r, 8, vid_res.hovered());
                        if vid_res.clicked() {
                            switch_back = true;
                        }
                        vid_res.context_menu(|ui| {
                            if ui.button("Return to video").clicked() {
                                switch_back = true;
                                ui.close();
                            }
                            if ui.button("Reset position & size").clicked() {
                                reset_layout = true;
                                ui.close();
                            }
                            if ui.button("Stop & close").clicked() {
                                close_player = true;
                                ui.close();
                            }
                        });
                        vid_res
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Click to return · Drag to move · Right-click to reset");
                        let mini_btn = |ui: &mut Ui, kind: &str, tip: &str| -> bool {
                            let (r, res) = ui.allocate_exact_size(vec2(26., 26.), Sense::click());
                            let p = ui.painter();
                            let c = r.center();
                            if res.hovered() || res.is_pointer_button_down_on() {
                                p.circle_filled(
                                    c,
                                    13.,
                                    if res.is_pointer_button_down_on() {
                                        colors.active
                                    } else {
                                        colors.hover
                                    },
                                );
                            }
                            let ink = if res.hovered() {
                                colors.white
                            } else {
                                colors.body
                            };
                            let s = Stroke::new(1.6, ink);
                            match kind {
                                "play" => {
                                    p.add(Shape::convex_polygon(
                                        vec![
                                            c + vec2(-3.5, -6.),
                                            c + vec2(6., 0.),
                                            c + vec2(-3.5, 6.),
                                        ],
                                        ink,
                                        Stroke::NONE,
                                    ));
                                }
                                "pause" => {
                                    for dx in [-3., 3.] {
                                        p.rect_filled(
                                            Rect::from_center_size(
                                                c + vec2(dx, 0.),
                                                vec2(3.2, 12.),
                                            ),
                                            1,
                                            ink,
                                        );
                                    }
                                }
                                "expand" => {
                                    p.line_segment([c + vec2(-4.5, 4.5), c + vec2(4.5, -4.5)], s);
                                    p.line_segment([c + vec2(-0.5, -4.5), c + vec2(4.5, -4.5)], s);
                                    p.line_segment([c + vec2(4.5, -4.5), c + vec2(4.5, 0.5)], s);
                                }
                                "minimize" => {
                                    p.line_segment([c + vec2(-5., 2.), c + vec2(5., 2.)], s);
                                }
                                _ => {
                                    p.line_segment([c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)], s);
                                    p.line_segment([c + vec2(4.5, -4.5), c + vec2(-4.5, 4.5)], s);
                                }
                            }
                            res.on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(tip)
                                .clicked()
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.;
                            if mini_btn(
                                ui,
                                if paused { "play" } else { "pause" },
                                if paused { "Play" } else { "Pause" },
                            ) {
                                toggle_pause = true;
                            }
                            let right_buttons = if allow_bg { 3 } else { 2 };
                            let text_w =
                                (ui.available_width() - right_buttons as f32 * 30. - 4.).max(52.);
                            let (tr, tres) =
                                ui.allocate_exact_size(vec2(text_w, 32.), Sense::click_and_drag());
                            ui.painter().circle_filled(
                                pos2(tr.left() + 4., tr.top() + 8.5),
                                3.,
                                if paused { colors.muted } else { ACCENT },
                            );
                            elide(
                                ui,
                                Rect::from_min_size(
                                    tr.min + vec2(11., 0.),
                                    vec2((text_w - 11.).max(20.), 17.),
                                ),
                                &title,
                                med(12.5),
                                colors.white,
                            );
                            let clock = if len > 0. {
                                format!("{} / {}", time(pos), time(len))
                            } else {
                                time(pos)
                            };
                            elide(
                                ui,
                                Rect::from_min_size(tr.min + vec2(0., 17.), vec2(text_w, 15.)),
                                &clock,
                                reg(11.5),
                                colors.muted,
                            );
                            if tres.dragged() {
                                move_delta += tres.drag_delta();
                                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                            } else if tres.clicked() {
                                switch_back = true;
                            }
                            tres.on_hover_cursor(CursorIcon::Grab)
                                .on_hover_text("Click to return · Drag to move");
                            if mini_btn(ui, "expand", "Return to video tab") {
                                switch_back = true;
                            }
                            if allow_bg
                                && mini_btn(
                                    ui,
                                    "minimize",
                                    if bg_video {
                                        "Hide miniplayer (keep playing in background)"
                                    } else {
                                        "Hide miniplayer (keep playing audio)"
                                    },
                                )
                            {
                                minimize_audio = true;
                            }
                            if mini_btn(ui, "close", "Stop & close miniplayer") {
                                close_player = true;
                            }
                        });
                    })
                    .response;
                let outer = frame_resp.rect;
                rim(ui.painter(), outer, 12, frame_resp.hovered());
                // Top-left & bottom-right corner resize handles so the miniplayer can be
                // resized cleanly whether docked bottom-right or dragged elsewhere.
                let nw_rect = Rect::from_min_size(outer.left_top(), vec2(20., 20.));
                let nw_res =
                    ui.interact(nw_rect, Id::unique("miniplayer-resize-nw"), Sense::drag());
                if nw_res.hovered() || nw_res.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
                }
                if nw_res.dragged() {
                    resize_nw += nw_res.drag_delta();
                }
                let nw_ink = if nw_res.hovered() || nw_res.dragged() {
                    ACCENT
                } else {
                    colors.muted.gamma_multiply(0.75)
                };
                for offset in [4., 8.] {
                    ui.painter().line_segment(
                        [
                            outer.left_top() + vec2(offset, 12.),
                            outer.left_top() + vec2(12., offset),
                        ],
                        Stroke::new(1.5, nw_ink),
                    );
                }
                nw_res.on_hover_text("Drag to resize miniplayer");
                let se_rect =
                    Rect::from_min_size(outer.right_bottom() - vec2(18., 18.), vec2(18., 18.));
                let se_res =
                    ui.interact(se_rect, Id::unique("miniplayer-resize-se"), Sense::drag());
                if se_res.hovered() || se_res.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
                }
                if se_res.dragged() {
                    resize_se += se_res.drag_delta();
                }
                if se_res.hovered() || se_res.dragged() {
                    for offset in [4., 8.] {
                        ui.painter().line_segment(
                            [
                                outer.right_bottom() - vec2(offset, 12.),
                                outer.right_bottom() - vec2(12., offset),
                            ],
                            Stroke::new(1.5, ACCENT),
                        );
                    }
                }
                se_res.on_hover_text("Drag to resize miniplayer");
            });
        if reset_layout {
            self.prefs.miniplayer_width = 320.;
            self.prefs.miniplayer_pos = None;
        } else if resize_nw != Vec2::ZERO {
            let delta = if resize_nw.x.abs() >= resize_nw.y.abs() {
                -resize_nw.x
            } else {
                -resize_nw.y * 16. / 9.
            };
            let new_w = (card_w + delta).clamp(230., max_w);
            let actual_dw = new_w - card_w;
            let actual_dh = (actual_dw * 9. / 16.).round();
            card_w = new_w;
            let new_h = ((card_w - pad * 2.) * 9. / 16.).round() + 56.;
            let max_x = (screen.right() - card_w - 10.).max(min_x);
            let max_y = (screen.bottom() - new_h - 10.).max(min_y);
            cur_pos.x = (cur_pos.x - actual_dw).clamp(min_x, max_x);
            cur_pos.y = (cur_pos.y - actual_dh).clamp(min_y, max_y);
            self.prefs.miniplayer_width = card_w;
            if self.prefs.miniplayer_pos.is_some() {
                self.prefs.miniplayer_pos = Some([cur_pos.x, cur_pos.y]);
            }
        } else if resize_se != Vec2::ZERO {
            let delta = if resize_se.x.abs() >= resize_se.y.abs() {
                resize_se.x
            } else {
                resize_se.y * 16. / 9.
            };
            card_w = (card_w + delta).clamp(230., max_w);
            self.prefs.miniplayer_width = card_w;
        } else if move_delta != Vec2::ZERO {
            cur_pos.x = (cur_pos.x + move_delta.x).clamp(min_x, max_x);
            cur_pos.y = (cur_pos.y + move_delta.y).clamp(min_y, max_y);
            self.prefs.miniplayer_pos = Some([cur_pos.x, cur_pos.y]);
        }
        if switch_back {
            self.switch(p_idx);
        } else if toggle_pause {
            self.toggle_player_pause();
        } else if minimize_audio {
            self.miniplayer_dismissed = true;
        } else if close_player {
            self.stop_player();
        }
    }
}
impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        if self.prefs.backdrop_mode() != "acrylic" || self.backdrop == Backdrop::Solid {
            if self.prefs.light {
                return Rgba::from(Color32::from_rgb(199, 205, 213)).to_array();
            }
            Rgba::from(Color32::from_rgb(28, 32, 38)).to_array()
        } else {
            [0.; 4]
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui)
    }
}
impl App {
    fn draw(&mut self, ui: &mut Ui) {
        let colors = Palette::for_ui(ui);
        let prev = self.prefs.clone();
        self.drain();
        self.extras();
        if self.extra.undo.is_some()
            && self
                .notice
                .as_ref()
                .is_none_or(|(start, _)| start.elapsed().as_secs() >= 5)
        {
            self.extra.undo = None;
        }
        self.shortcuts();
        if !self.full {
            if self.prefs.backdrop_mode() == "wallpaper" {
                if self.wallpaper.is_none() && self.wallpaper_rx.is_none() {
                    self.refresh_wallpaper();
                }
                if let Some(tex) = &self.wallpaper {
                    let screen = ui.ctx().content_rect();
                    let ratio = (screen.width() / screen.height().max(1.)) / tex.aspect_ratio();
                    let uv = Rect::from_center_size(
                        pos2(0.5, 0.5),
                        vec2(ratio.min(1.), (1. / ratio).min(1.)),
                    );
                    ui.ctx().layer_painter(LayerId::background()).image(
                        tex.id(),
                        screen,
                        uv,
                        Color32::WHITE,
                    );
                }
            }
            self.ctx.input(|i| {
                let v = i.viewport();
                if let Some(max) = v.maximized {
                    self.prefs.maximized = max;
                    if max
                        && let Some(r) = v.outer_rect
                        && r.width() > 200.
                        && r.height() > 200.
                    {
                        self.prefs.origin = Some([r.min.x + 24., r.min.y + 24.]);
                    }
                    if !max
                        && let Some(r) = v.inner_rect
                        && r.width() >= 820.
                    {
                        self.prefs.origin = v.outer_rect.map(|r| [r.min.x, r.min.y]);
                        self.prefs.size = [r.width(), r.height()]
                    }
                }
            });
            if !self.extra.queue.is_empty() {
                Panel::bottom("queue").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .button(format!("Play next  ·  {}", self.extra.queue.len()))
                            .clicked()
                            && let Some(item) = self.extra.queue.pop_front()
                        {
                            self.open(item.page(), false);
                        }
                        if ui.button("Clear queue").clicked() {
                            self.extra.queue.clear();
                        }
                        if let Some(item) = self.extra.queue.front() {
                            ui.add(Label::new(&item.title).truncate());
                        }
                    });
                });
            }
            self.navigation(ui);
            self.chrome(ui);
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(if self.full {
                Color32::BLACK
            } else {
                colors.base
            }))
            .show(ui, |ui| {
                if self.full {
                    self.watch(ui);
                    return;
                }
                let id = self.tab().id;
                let scroll = ScrollArea::vertical()
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::NONE
                            .inner_margin(Margin::symmetric(26, 22))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                if let Some(e) = &self.error {
                                    ui.colored_label(Color32::LIGHT_RED, e);
                                }
                                if !self.tab().data.error.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.colored_label(
                                            Color32::LIGHT_RED,
                                            &self.tab().data.error,
                                        );
                                        if ui.button("Retry").clicked() {
                                            self.load(self.tab().page.clone())
                                        }
                                    });
                                }
                                self.content(ui);
                            });
                    });
                let offset_y = scroll.state.offset().y;
                let near_bottom = offset_y > 40.
                    && scroll.content_size.y > scroll.inner_rect.height() + 40.
                    && offset_y + scroll.inner_rect.height() >= scroll.content_size.y - 160.;
                let pushing_down = ui.input(|i| {
                    i.smooth_scroll_delta.y < -1.
                        || offset_y + scroll.inner_rect.height() >= scroll.content_size.y - 36.
                });
                if near_bottom && pushing_down && !self.tab().busy && !self.tab().loading_more {
                    let can_auto_more = match &self.tab().page {
                        Page::Channel(..) | Page::Search(..) | Page::Remote(_) => {
                            !self.tab().data.more.is_empty()
                        }
                        Page::Home => {
                            !self.tab().data.items.is_empty()
                                && self.tab().data.items.len() < 180
                                && !self.tab().home_exhausted
                        }
                        _ => false,
                    };
                    if can_auto_more {
                        self.more();
                    }
                }
            });
        if self.extra.pip {
            self.floating_video();
        }
        if !self.full
            && !self.extra.pip
            && self.prefs.miniplayer
            && !self.miniplayer_dismissed
            && self.player.is_some()
            && let Some(p_idx) = self.player_tab_index()
            && p_idx != self.active
        {
            self.miniplayer(p_idx);
        }
        let mut undo = false;
        let mut trigger_update = false;
        if let Some((start, text)) = &self.notice
            && start.elapsed().as_secs_f32() < 5.
        {
            let can_install = self.extra.available_release.is_some()
                && !self.extra.updating
                && text.starts_with("Ember ")
                && text.ends_with("available");
            Area::new(Id::unique("toast"))
                .anchor(Align2::CENTER_BOTTOM, [0., -26.])
                .order(Order::Foreground)
                .show(&self.ctx, |ui| {
                    Frame::NONE
                        .fill(colors.raised)
                        .inner_margin(14)
                        .stroke(Stroke::new(1., colors.line))
                        .corner_radius(12)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(text);
                                if self.extra.undo.is_some() {
                                    undo = ui.button("Undo").clicked();
                                } else if can_install {
                                    trigger_update =
                                        ui.button(txt("Install", 14., ACCENT)).clicked();
                                }
                            });
                        });
                });
            self.ctx
                .request_repaint_after(Duration::from_millis(5000).saturating_sub(start.elapsed()))
        }
        if trigger_update {
            self.notice = None;
            self.install_update();
        }
        if undo && let Some(u) = self.extra.undo.take() {
            if let crate::store::Undo::History(id, ..) = &u {
                for t in &mut self.tabs {
                    if t.page == Page::Watch(id.clone()) {
                        t.suppress_record = false;
                    }
                }
            }
            let result = self.db.undo(u, &mut self.prefs);
            if self.check(result).is_some() {
                self.notice = None;
                self.invalidate_home();
                self.refresh_local();
                if matches!(self.tab().page, Page::Watch(_)) {
                    self.more_related();
                }
            }
        }
        if prev.yt_lang != self.prefs.yt_lang {
            api::set_yt_lang(&self.prefs.yt_lang);
            self.invalidate_home();
        }
        if prev.cookies_browser != self.prefs.cookies_browser {
            api::set_cookies_browser(&self.prefs.cookies_browser);
            self.clear_streams();
        }
        if prev.hide_shorts != self.prefs.hide_shorts
            || prev.hide_watched != self.prefs.hide_watched
            || prev.boosted != self.prefs.boosted
            || prev.keywords != self.prefs.keywords
            || prev.personalized != self.prefs.personalized
        {
            self.invalidate_home();
        }
        if (prev.fallback && !self.prefs.fallback)
            || (prev.remember && !self.prefs.remember)
            || prev.audio_lang != self.prefs.audio_lang
        {
            self.clear_streams();
        }
        if prev.light != self.prefs.light {
            apply_theme(&self.ctx, self.prefs.light);
            if self.prefs.backdrop_mode() == "wallpaper" {
                self.refresh_wallpaper();
            }
        }
        if prev != self.prefs {
            self.save_after = Some(Instant::now() + Duration::from_millis(350));
        }
        if let Some(deadline) = self.save_after {
            if deadline > Instant::now() {
                self.ctx
                    .request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            } else {
                self.save_after = None;
                self.check(self.db.save(&self.prefs));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Opt in separately from the short live suite. Drive the real Watch page
    // including texture updates, fallback, navigation and history checkpoints.
    #[test]
    #[ignore = "set RETUBE_SOAK_SECONDS to run an extended muted playback test"]
    fn sustained_watch() -> anyhow::Result<()> {
        let Ok(value) = std::env::var("RETUBE_SOAK_SECONDS") else {
            return Ok(());
        };
        let target = value.parse::<u64>()?.clamp(10, 600);
        let dir = std::env::temp_dir().join(format!(
            "ember-soak-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let ctx = Context::default();
        crate::style::setup(&ctx, false);
        let prefs = crate::store::Settings {
            volume: 0.,
            fallback: true,
            ..Default::default()
        };
        let mut app = App::new(
            ctx.clone(),
            crate::store::Store::open(&dir)?,
            prefs,
            Backdrop::Solid,
            Page::Watch("aqz-KE-bpKQ".into()),
        );
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 900.))),
            ..Default::default()
        };
        let begin = Instant::now();
        let mut last = None;
        let mut report = 10;
        let mut frames = 0;
        let mut longest = Duration::ZERO;
        let mut stalls = 0;
        loop {
            let tick = Instant::now();
            let output = ctx.run_ui(input.clone(), |ui| app.draw(ui));
            let _meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
            let t = app.tab();
            anyhow::ensure!(
                t.data.error.is_empty(),
                "at {:.2}s: {}",
                t.pos,
                t.data.error
            );
            if let Some(texture) = &app.frame
                && output
                    .textures_delta
                    .set
                    .iter()
                    .any(|(id, _)| *id == texture.id())
            {
                frames += 1;
                if let Some(prev) = last.replace(tick) {
                    let gap = tick.duration_since(prev);
                    longest = longest.max(gap);
                    if gap > Duration::from_millis(250) {
                        stalls += 1;
                        println!("gap {gap:?} at {:.2}s", t.pos)
                    }
                } else {
                    println!("first frame {:?}", begin.elapsed())
                }
            }
            if t.pos >= report as f64 || t.pos >= target as f64 {
                let s = t.data.streams.as_ref().unwrap();
                println!(
                    "{:.2}s {} {}p frames={frames} max_gap={longest:?} gaps_over_250ms={stalls}",
                    t.pos, s.quality, s.height
                );
                report += 10;
            }
            if t.pos >= target as f64 {
                break;
            }
            anyhow::ensure!(
                begin.elapsed().as_secs() < target + 60,
                "timed out at {:.2}s",
                t.pos
            );
            std::thread::sleep(Duration::from_millis(16).saturating_sub(tick.elapsed()));
        }
        app.open(Page::History, false);
        anyhow::ensure!(
            last.is_some_and(|t| t.elapsed() < Duration::from_secs(1)),
            "video stopped advancing"
        );
        assert!(app.player.is_none() && app.frame.is_none());
        assert!(app.db.position("aqz-KE-bpKQ") >= target as f64);
        drop(app);
        for name in ["library.sqlite3", "settings.json"] {
            std::fs::remove_file(dir.join(name))?
        }
        std::fs::remove_dir(dir)?;
        anyhow::ensure!(frames > target * 10, "too few video frames");
        Ok(())
    }
    #[test]
    #[ignore = "uses live streams and muted WASAPI"]
    fn long_jumps_and_resume() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("ember-jumps-{}", std::process::id()));
        let prefs = crate::store::Settings {
            volume: 0.,
            fallback: true,
            quality: 4320,
            ..Default::default()
        };
        let page = Page::Watch("aqz-KE-bpKQ".to_owned());
        let mut app = App::new(
            Context::default(),
            crate::store::Store::open(&dir)?,
            prefs,
            Backdrop::Solid,
            page.clone(),
        );
        let wait = |app: &mut App, position: f64, label: &str| -> anyhow::Result<()> {
            let begin = Instant::now();
            loop {
                app.drain();
                let t = app.tab();
                anyhow::ensure!(t.data.error.is_empty(), "{}", t.data.error);
                if !t.busy
                    && !app.waiting_for_frame
                    && app.frame.is_some()
                    && t.pos >= position + 0.1
                {
                    println!(
                        "{label}: {:?} to {:.2}s via {}",
                        begin.elapsed(),
                        t.pos,
                        t.data.streams.as_ref().unwrap().quality
                    );
                    anyhow::ensure!(t.pos < position + 1.);
                    return Ok(());
                }
                anyhow::ensure!(begin.elapsed().as_secs() < 40, "timeout at {}", t.pos);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(&mut app, 0., "start")?;
        wait(&mut app, 13., "preroll")?;
        for pos in [300., 510.] {
            app.seek(pos);
            assert!(app.frame.is_some());
            wait(&mut app, pos, "jump")?;
        }
        let height = app.tab().data.streams.as_ref().unwrap().height;
        app.open(Page::History, false);
        app.open(page.clone(), false);
        wait(&mut app, 510., "resume")?;
        let was_resolved = app.tab().data.streams.as_ref().unwrap().quality == "yt-dlp";
        let prefs = app.prefs.clone();
        drop(app);
        let db = crate::store::Store::open(&dir)?;
        if was_resolved {
            anyhow::ensure!(
                db.resume_bytes("aqz-KE-bpKQ").is_some(),
                "missing protected cache"
            );
        }
        let mut app = App::new(Context::default(), db, prefs, Backdrop::Solid, page);
        wait(&mut app, 510., "restart")?;
        assert_eq!(height, app.tab().data.streams.as_ref().unwrap().height);
        let page = app.tab().page.clone();
        let prefs = app.prefs.clone();
        drop(app);
        // Simulate a later session in which saved playback links have expired.
        let db = crate::store::Store::open(&dir)?;
        db.clear_resume()?;
        let at = db.position("aqz-KE-bpKQ");
        let mut app = App::new(Context::default(), db, prefs, Backdrop::Solid, page);
        wait(&mut app, at, "uncached resume")?;
        let page = app.tab().page.clone();
        let prefs = app.prefs.clone();
        drop(app);
        let db = crate::store::Store::open(&dir)?;
        db.clear_resume()?;
        let at = db.position("aqz-KE-bpKQ");
        let mut app = App::new(Context::default(), db, prefs, Backdrop::Solid, Page::Home);
        let before = Instant::now();
        while before.elapsed() < Duration::from_secs(9) {
            app.drain();
            assert!(app.player.is_none());
            std::thread::sleep(Duration::from_millis(25));
        }
        app.open(page, false);
        wait(
            &mut app,
            at,
            "resume after nine seconds on Home (no saved links)",
        )?;
        drop(app);
        for name in ["library.sqlite3", "settings.json"] {
            std::fs::remove_file(dir.join(name))?;
        }
        std::fs::remove_dir(dir)?;
        Ok(())
    }
    #[test]
    fn shell_and_navigation() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ember-shell-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let db = crate::store::Store::open(&dir)?;
        let ctx = Context::default();
        crate::style::setup(&ctx, false);
        let mut app = App::new(
            ctx.clone(),
            db,
            Default::default(),
            Backdrop::Solid,
            Page::History,
        );
        app.open(Page::Settings, false);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 800.))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input.clone(), |ui| app.draw(ui));
        ctx.memory_mut(|m| m.request_focus(Id::unique("suggestion-keywords")));
        input.events = vec![Event::Text("rock climbing,".into())];
        let _ = ctx.run_ui(input.clone(), |ui| app.draw(ui));
        assert_eq!(app.prefs.keywords, ["rock climbing"]);
        input.events = vec![Event::Paste(" clay, jazz,clay,".into())];
        let _ = ctx.run_ui(input, |ui| app.draw(ui));
        assert_eq!(app.prefs.keywords, ["rock climbing", "clay", "jazz"]);
        app.open(Page::Playlists, true);
        assert_eq!(app.tabs.len(), 2);
        app.switch(0);
        app.travel(true);
        assert_eq!(app.tab().page, Page::History);
        app.travel(false);
        assert_eq!(app.tab().page, Page::Settings);
        app.close(0);
        assert_eq!(app.tab().page, Page::Playlists);
        let dev_list = app.db.create_offline_list("DevVideos")?;
        for width in [820., 1280., 1920.] {
            app.prefs.light = width == 1280.;
            apply_theme(&ctx, app.prefs.light);
            for page in [
                Page::Settings,
                Page::Playlists,
                Page::Downloads,
                Page::History,
                Page::Home,
                Page::Watch("sample".into()),
                Page::Search("Rust".into(), Filters::default()),
            ] {
                app.current().page = page.clone();
                app.current().offline_playlist = None;
                app.current().data.video = matches!(page, Page::Watch(_)).then(|| Item {
                    title: "Test video".into(),
                    channel: "Test creator".into(),
                    owner: "owner".into(),
                    ..Default::default()
                });
                app.current().data.channel_id = "owner".into();
                app.current().data.streams = matches!(page, Page::Watch(_)).then(|| api::Streams {
                    video: String::new(),
                    audio: None,
                    quality: "test".into(),
                    height: 720,
                    choices: Default::default(),
                });
                if matches!(page, Page::Watch(_)) {
                    app.current().data.subtitles = vec![
                        crate::subtitles::Track {
                            lang: "en".into(),
                            label: "English".into(),
                            auto: false,
                            source: crate::subtitles::TrackSource::Url(String::new()),
                        },
                        crate::subtitles::Track {
                            lang: "tr".into(),
                            label: "Turkish (auto)".into(),
                            auto: true,
                            source: crate::subtitles::TrackSource::Url(String::new()),
                        },
                    ];
                    app.current().subtitle_lang = Some("en".into());
                    app.current().subtitle_cues = vec![crate::subtitles::Cue {
                        start: 0.,
                        end: 10.,
                        text: "Hello Ember captions".into(),
                    }];
                } else {
                    app.current().data.subtitles.clear();
                    app.current().subtitle_lang = None;
                    app.current().subtitle_cues.clear();
                }
                app.current().data.items = (0..8)
                    .map(|n| Item {
                        id: n.to_string(),
                        title: format!("Sample title {n}"),
                        duration: "10:12".into(),
                        channel: "Example channel".into(),
                        ..Default::default()
                    })
                    .collect();
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
                    ..Default::default()
                };
                let _ = ctx.run_ui(input.clone(), |ui| app.draw(ui));
                let out = ctx.run_ui(input.clone(), |ui| app.draw(ui));
                if matches!(page, Page::Watch(_)) {
                    assert_eq!(ctx.global_style().visuals.dark_mode, !app.prefs.light);
                    if width == 820. {
                        let center = |label: &str| {
                            out.shapes
                                .iter()
                                .find_map(|s| match &s.shape {
                                    Shape::Text(t) if t.galley.text() == label => {
                                        Some(t.pos.y + t.galley.size().y / 2.)
                                    }
                                    _ => None,
                                })
                                .unwrap_or_else(|| panic!("missing {label}"))
                        };
                        for label in ["Test creator", "Save to playlist"] {
                            assert!(
                                (center(label) - center("Subscribe")).abs() < 1.5,
                                "{label} is off center"
                            );
                        }
                    }
                    let controls = |out: &FullOutput| {
                        out.shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                Shape::Text(t) if t.galley.text() == "0:00" => Some(t.pos),
                                _ => None,
                            })
                            .expect("playback clock")
                    };
                    app.current().busy = true;
                    let loading = ctx.run_ui(input.clone(), |ui| app.draw(ui));
                    assert_eq!(controls(&loading), controls(&out));
                    app.full = true;
                    let fullscreen = ctx.run_ui(input.clone(), |ui| app.draw(ui));
                    let clock = controls(&fullscreen);
                    assert!((735.0..795.0).contains(&clock.y), "{clock:?}");
                    assert!(clock.x > 100. && clock.x < width - 100.);
                    let quality_pos = |out: &FullOutput| {
                        out.shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                Shape::Text(t) if t.galley.text().contains("720p") => {
                                    Some(t.pos + vec2(6., 6.))
                                }
                                _ => None,
                            })
                            .expect("quality selector")
                    };
                    assert!(quality_pos(&out).x > controls(&out).x + 85.);
                    assert!(quality_pos(&fullscreen).x > clock.x + 85.);
                    app.full = false;
                    // Verify compact PiP keeps the quick quality selector visible even at 460×259.
                    app.extra.pip = true;
                    let pip_input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(460., 259.))),
                        ..Default::default()
                    };
                    let pip_out = ctx.run_ui(pip_input, |ui| {
                        CentralPanel::default()
                            .frame(Frame::NONE.fill(Color32::BLACK))
                            .show(ui, |ui| app.video(ui));
                    });
                    assert!(
                        out.shapes.iter().any(|s| matches!(
                            &s.shape,
                            Shape::Text(t) if t.galley.text().contains("Hello Ember captions")
                        )),
                        "missing subtitle caption overlay in watch view"
                    );
                    assert!(
                        out.shapes.iter().any(|s| matches!(
                            &s.shape,
                            Shape::Text(t) if t.galley.text().starts_with("CC")
                        )),
                        "missing CC selector in watch view"
                    );
                    assert!(
                        pip_out.shapes.iter().any(|s| matches!(
                            &s.shape,
                            Shape::Text(t) if t.galley.text().contains("720p")
                        )),
                        "missing quick quality selector in PiP"
                    );
                    assert!(
                        pip_out.shapes.iter().any(|s| matches!(
                            &s.shape,
                            Shape::Text(t) if t.galley.text().contains("Hello Ember captions")
                        )),
                        "missing subtitle caption overlay in PiP"
                    );
                    app.extra.pip = false;
                    let volume = app.prefs.volume;
                    app.mute();
                    assert_eq!(app.prefs.volume, 0.);
                    app.mute();
                    assert_eq!(app.prefs.volume, volume);
                    app.current().busy = false;
                }
                let labels: Vec<_> = out
                    .shapes
                    .iter()
                    .filter_map(|s| {
                        if let Shape::Text(t) = &s.shape {
                            Some((t.galley.text(), t.pos))
                        } else {
                            None
                        }
                    })
                    .collect();
                assert!(labels.iter().any(|(t, _)| *t == "Ember"));
                if page == Page::Home {
                    assert!(
                        labels
                            .iter()
                            .any(|(t, pos)| *t == "Sample title 0" && pos.x > 232. && pos.y < 650.)
                    )
                }
                if page == Page::Downloads {
                    assert!(
                        labels.iter().any(|(t, _)| t.contains("DevVideos")),
                        "missing custom offline list chip on Downloads page"
                    );
                }
                if page == Page::Settings {
                    assert!(!labels.iter().any(|(t, _)| *t == "Search YouTube"))
                }
                assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
            }
        }
        // A burst of jumps should leave a single pending decoder restart.
        app.current().data.streams = Some(api::Streams {
            video: String::new(),
            audio: None,
            quality: "test".into(),
            height: 720,
            choices: Default::default(),
        });
        app.current().data.duration = 600.;
        app.current().pos = 20.;
        app.skip_by(10.);
        app.skip_by(10.);
        app.skip_by(-5.);
        assert_eq!(app.tab().pos, 35.);
        assert!(app.player.is_none() && app.extra.skip_deadline.is_some());
        app.extra.skip_deadline = None;
        app.current().data.streams = None;
        app.toggle_pip();
        assert!(app.extra.pip);
        app.toggle_pip();
        let active = app.active;
        app.background(Page::History);
        assert_eq!(app.active, active);
        assert!(app.tabs.last().unwrap().deferred);
        app.close(app.tabs.len() - 1);
        assert_eq!(app.extra.closed.back(), Some(&Page::History));
        // Exercise Offline playback with a custom playlist sidebar and offline subtitles.
        app.current().page = Page::Offline("Intro [aaaaaaaaaaa].mp4".into());
        app.current().pos = 0.;
        app.current().data.title = "Intro".into();
        app.current().data.streams = Some(api::Streams {
            video: String::new(),
            audio: None,
            quality: "local".into(),
            height: 0,
            choices: Default::default(),
        });
        app.current().data.subtitles = vec![crate::subtitles::Track {
            lang: "tr".into(),
            label: "Turkish".into(),
            auto: false,
            source: crate::subtitles::TrackSource::File(dir.join("missing.vtt")),
        }];
        app.current().subtitle_lang = Some("tr".into());
        app.current().subtitle_cues = vec![crate::subtitles::Cue {
            start: 0.,
            end: 15.,
            text: "Merhaba çevrimdışı".into(),
        }];
        app.current().offline_playlist = Some(crate::downloads::OfflinePlaylist {
            list_id: dev_list,
            list_name: "DevVideos".into(),
            items: vec![
                crate::downloads::OfflinePlaylistItem {
                    file: "Intro [aaaaaaaaaaa].mp4".into(),
                    title: "Intro".into(),
                    channel: "Dev Channel".into(),
                    duration: "5:00".into(),
                    thumb_key: String::new(),
                },
                crate::downloads::OfflinePlaylistItem {
                    file: "Part 2 [bbbbbbbbbbb].mp4".into(),
                    title: "Part 2".into(),
                    channel: "Dev Channel".into(),
                    duration: "12:34".into(),
                    thumb_key: String::new(),
                },
            ],
            index: 0,
        });
        let offline_input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
            ..Default::default()
        };
        let _ = ctx.run_ui(offline_input.clone(), |ui| app.draw(ui));
        let offline_out = ctx.run_ui(offline_input, |ui| app.draw(ui));
        assert!(
            offline_out.shapes.iter().any(|s| matches!(
                &s.shape,
                Shape::Text(t) if t.galley.text() == "OFFLINE PLAYLIST"
            )),
            "missing offline playlist sidebar header"
        );
        assert!(
            offline_out.shapes.iter().any(|s| matches!(
                &s.shape,
                Shape::Text(t) if t.galley.text() == "DevVideos"
            )),
            "missing offline playlist name"
        );
        assert!(
            offline_out.shapes.iter().any(|s| matches!(
                &s.shape,
                Shape::Text(t) if t.galley.text().contains("Merhaba çevrimdışı")
            )),
            "missing offline subtitle caption"
        );
        app.toggle_subtitles();
        assert_eq!(app.tab().subtitle_lang, None);
        // Verify sidebar navigation opens Settings in a new tab while watching a video,
        // without vanishing the video tab, and reuses that Settings tab on repeat clicks.
        let tabs_before = app.tabs.len();
        app.open_sidebar(Page::Settings, false);
        assert_eq!(app.tabs.len(), tabs_before + 1);
        assert_eq!(app.tab().page, Page::Settings);
        assert!(matches!(app.tabs[0].page, Page::Offline(_)));
        app.switch(0);
        app.open_sidebar(Page::Settings, false);
        assert_eq!(app.tabs.len(), tabs_before + 1);
        assert_eq!(app.tab().page, Page::Settings);
        app.close(app.active);
        // Verify always-on wallpaper backdrop mode renders cleanly without panicking.
        app.prefs.set_backdrop_mode("wallpaper");
        app.wallpaper = Some(ctx.load_texture(
            "test-wallpaper",
            crate::load_wallpaper_gradient(false),
            TextureOptions::LINEAR,
        ));
        let wp_out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        assert!(
            !ctx.tessellate(wp_out.shapes, wp_out.pixels_per_point)
                .is_empty()
        );
        app.prefs.set_backdrop_mode("acrylic");
        // Verify Channel page Videos/Playlists tabs and Latest/Popular/Oldest sort chips.
        app.current().page = Page::Channel("UC123".into(), String::new());
        app.current().data.title = "Creator".into();
        app.current().channel_playlists = false;
        app.current().sort_chips = vec![
            ("Latest".into(), "t1".into()),
            ("Popular".into(), "t2".into()),
            ("Oldest".into(), "t3".into()),
        ];
        let ch_out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        for expected in ["Videos", "Playlists", "Latest", "Popular", "Oldest"] {
            assert!(
                ch_out
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == expected)),
                "missing channel control {expected}"
            );
        }
        // Verify remote playlist page shows one-click Download playlist offline button.
        app.current().page = Page::Remote("PL123".into());
        app.current().data.title = "Dev Course".into();
        app.current().data.items = vec![
            Item {
                id: "aaaaaaaaaaa".into(),
                title: "Lesson 1".into(),
                ..Default::default()
            },
            Item {
                id: "bbbbbbbbbbb".into(),
                title: "Lesson 2".into(),
                ..Default::default()
            },
        ];
        let pl_out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        assert!(
            pl_out.shapes.iter().any(|s| matches!(
                &s.shape,
                Shape::Text(t) if t.galley.text().contains("Download playlist offline (2)")
            )),
            "missing Download playlist offline button"
        );
        // Verify Playback Settings expose miniplayer and background-tab audio toggles.
        app.current().page = Page::Settings;
        app.extra.filter = "miniplayer".into();
        let set_out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        assert!(
            set_out.shapes.iter().any(|s| matches!(
                &s.shape,
                Shape::Text(t) if t.galley.text().contains("Show in-app miniplayer")
            )),
            "missing miniplayer setting checkbox"
        );
        assert!(
            set_out.shapes.iter().any(|s| matches!(
                &s.shape,
                Shape::Text(t) if t.galley.text().contains("Always play (video & audio)")
            )),
            "missing always-play background setting"
        );
        app.extra.filter.clear();
        app.current().offline_playlist = None;
        app.current().data.streams = None;
        app.current().data.subtitles.clear();
        app.current().subtitle_cues.clear();
        // Exercise a real secondary click on the first result, including the
        // popup's initial sizing pass.
        app.current().page = Page::History;
        app.current().data.items = vec![Item {
            id: "test".into(),
            title: "History menu".into(),
            ..Default::default()
        }];
        let pos = pos2(320., 230.);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 800.))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input.clone(), |ui| app.draw(ui));
        for pressed in [true, false] {
            input.events = vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ];
            let _ = ctx.run_ui(input.clone(), |ui| app.draw(ui));
        }
        input.events.clear();
        let menu = ctx.run_ui(input, |ui| app.draw(ui));
        assert!(
            menu.shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Open in new tab"))
        );
        assert!(
            menu.shapes.iter().any(
                |s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Remove from history")
            )
        );
        drop(app);
        for name in ["library.sqlite3", "settings.json"] {
            std::fs::remove_file(dir.join(name))?
        }
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}

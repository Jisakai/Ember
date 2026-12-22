impl App {
    pub fn download_button(&mut self, ui: &mut Ui, i: &Item) {
        let cap = self
            .tab()
            .resolution
            .filter(|_| self.tab().page == i.page())
            .unwrap_or(self.prefs.quality);
        if ui
            .button("Download")
            .on_hover_text(format!("Save MP4 up to {cap}p in Ember / Downloads"))
            .clicked()
        {
            let message = self.downloads.enqueue(i, cap, &self.prefs.audio_lang);
            self.notify(message);
            ui.ctx().request_repaint();
        }
    }
    pub fn check_updates(&mut self) {
        if self.extra.updates.is_some() || self.extra.updating {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.extra.updates = Some(rx);
        self.extra.available_release = None;
        self.extra.status = "Checking…".into();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::polish::UpdateEvent::Checked(
                crate::polish::check_release(),
            ));
            ctx.request_repaint();
        });
    }
    pub fn install_update(&mut self) {
        if self.extra.updating {
            return;
        }
        let Some(release) = self.extra.available_release.clone() else {
            return;
        };
        if !release.has_package() {
            self.ctx.open_url(OpenUrl::new_tab(release.html_url));
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.extra.updates = Some(rx);
        self.extra.updating = true;
        self.extra.status = format!("Downloading {}…", release.tag);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let event = match crate::polish::install_release(&release, &tx, &ctx) {
                Ok(()) => crate::polish::UpdateEvent::ReadyToRestart,
                Err(e) => crate::polish::UpdateEvent::Failed(e.to_string()),
            };
            let _ = tx.send(event);
            ctx.request_repaint();
        });
    }
    fn remove_playlist(&mut self, id: i64, item: &str) {
        if let Some(u) = self.check(self.db.remove_item(id, item)) {
            self.notify("Removed from playlist");
            self.extra.undo = Some(u);
        }
        self.refresh_local();
    }
    fn item_menu(&mut self, ui: &mut Ui, i: &Item, list: Option<i64>) -> bool {
        let mut changed = false;
        if ui.button("Open in background tab").clicked() {
            self.background(i.page());
            ui.close();
        }
        if ui.button("Open in browser").clicked() {
            ui.ctx().open_url(OpenUrl::new_tab(i.page().url()));
            ui.close();
        }
        if i.is_channel {
            return false;
        }
        if i.is_playlist {
            if ui.button("Download playlist offline").clicked() {
                self.download_remote_playlist(i.id.clone(), i.title.clone());
                ui.close();
            }
            return false;
        }
        self.download_button(ui, i);
        if ui.button("Add to queue").clicked() {
            self.extra.queue.push_back(i.clone());
            self.notify("Added to queue");
            ui.close();
        }
        if let Some(l) = list
            && ui.button("Remove from playlist").clicked()
        {
            self.remove_playlist(l, &i.id);
            ui.close();
            return true;
        }
        ui.separator();
        let watched = self.db.watched(&i.id);
        let in_history =
            watched || self.db.resume_point(&i.id).0 > 0. || self.tab().page == Page::History;
        let remove = in_history && ui.button("Remove from history").clicked();
        if remove
            || ui
                .button(if watched {
                    "Mark as unwatched"
                } else {
                    "Mark as watched"
                })
                .clicked()
        {
            let mark = !remove && !watched;
            if let Some(old) = self.check(self.db.history_change(i, mark)) {
                for t in &mut self.tabs {
                    if t.page == i.page() {
                        t.suppress_record = true;
                    }
                }
                self.notify(if remove {
                    "Removed from history"
                } else if mark {
                    "Marked as watched"
                } else {
                    "Marked as unwatched"
                });
                if !mark {
                    self.extra.undo = old;
                }
                self.invalidate_home();
                self.refresh_local();
                changed = matches!(self.tab().page, Page::History | Page::Home);
            }
            ui.close();
        }
        if matches!(self.tab().page, Page::Home | Page::Watch(_)) {
            let ignore = ui.button("Not interested").clicked();
            if ignore
                || (!i.owner.is_empty() && ui.button("Don’t recommend this channel").clicked())
            {
                self.notify("Recommendation hidden");
                self.extra.undo = Some(if ignore {
                    self.prefs.ignored.push(i.id.clone());
                    crate::store::Undo::Ignore(i.id.clone())
                } else {
                    self.prefs.blocked.push(i.owner.clone());
                    crate::store::Undo::Block(i.owner.clone())
                });
                self.invalidate_home();
                ui.close();
            }
        }
        changed
    }
    pub fn toggle_pip(&mut self) {
        self.extra.pip = !self.extra.pip;
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }
    fn floating_video(&mut self) {
        let ctx = self.ctx.clone();
        let id = ViewportId::from_hash_of("ember-floating");
        let builder = ViewportBuilder::default()
            .with_title("Ember · Picture in picture")
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(true)
            .with_taskbar(false)
            .with_min_inner_size([320., 180.])
            .with_inner_size([460., 259.]);
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if ui.input(|i| {
                i.viewport().close_requested()
                    || i.key_pressed(Key::Escape)
                    || i.key_pressed(Key::P)
            }) {
                self.toggle_pip();
                return;
            }
            if ui.input(|i| i.key_pressed(Key::Space)) {
                self.play_pause();
            }
            if ui.input(|i| i.key_pressed(Key::M)) {
                self.mute();
            }
            if ui.input(|i| i.key_pressed(Key::C)) {
                self.toggle_subtitles();
            }
            if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                self.skip_by(-5.);
            }
            if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                self.skip_by(5.);
            }
            // Frameless edge/corner resize handles so the compact PiP stays resizable.
            use eframe::egui::viewport::ResizeDirection;
            let screen = ui.ctx().content_rect();
            let edge = 6.;
            let corner = 12.;
            if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                let left = pos.x <= screen.left() + edge;
                let right = pos.x >= screen.right() - edge;
                let top = pos.y <= screen.top() + edge;
                let bottom = pos.y >= screen.bottom() - edge;
                let c_left = pos.x <= screen.left() + corner;
                let c_right = pos.x >= screen.right() - corner;
                let c_top = pos.y <= screen.top() + corner;
                let c_bottom = pos.y >= screen.bottom() - corner;
                let dir = if (left || top) && c_left && c_top {
                    Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe))
                } else if (right || top) && c_right && c_top {
                    Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw))
                } else if (left || bottom) && c_left && c_bottom {
                    Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw))
                } else if (right || bottom) && c_right && c_bottom {
                    Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe))
                } else if left {
                    Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
                } else if right {
                    Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
                } else if top {
                    Some((ResizeDirection::North, CursorIcon::ResizeVertical))
                } else if bottom {
                    Some((ResizeDirection::South, CursorIcon::ResizeVertical))
                } else {
                    None
                };
                if let Some((resize_dir, cursor)) = dir {
                    ui.ctx().set_cursor_icon(cursor);
                    if ui.input(|i| i.pointer.primary_pressed()) {
                        ui.ctx()
                            .send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
                    }
                }
            }
            CentralPanel::default()
                .frame(Frame::NONE.fill(Color32::BLACK))
                .show(ui, |ui| self.video(ui));
        });
    }
    fn extras(&mut self) {
        let mut events = Vec::new();
        let mut disconnect = false;
        if let Some(rx) = &self.extra.updates {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnect = true;
                        break;
                    }
                }
            }
        }
        if disconnect {
            self.extra.updates = None;
            self.extra.updating = false;
        }
        for ev in events {
            match ev {
                crate::polish::UpdateEvent::Checked(result) => {
                    self.extra.updates = None;
                    match result {
                        Ok(Some(release)) => {
                            let tag = release.tag.clone();
                            self.extra.status = format!("{tag} available");
                            self.extra.available_release = Some(release);
                            self.notify(format!("Ember {tag} available"));
                        }
                        Ok(None) => {
                            self.extra.status = "Up to date".into();
                            self.extra.available_release = None;
                        }
                        Err(msg) => {
                            self.extra.status = msg;
                            self.extra.available_release = None;
                        }
                    }
                }
                crate::polish::UpdateEvent::Progress(msg) => {
                    self.extra.status = msg;
                }
                crate::polish::UpdateEvent::ReadyToRestart => {
                    self.extra.updates = None;
                    self.extra.updating = false;
                    self.extra.status = "Installing update…".into();
                    self.ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                crate::polish::UpdateEvent::Failed(msg) => {
                    self.extra.updates = None;
                    self.extra.updating = false;
                    self.extra.status = format!("Update failed: {msg}");
                }
            }
        }
        if let Some(p_idx) = self.player_tab_index()
            && self.player.is_some()
        {
            if self.extra.media.is_none() && !self.extra.media_failed {
                self.extra.media = crate::media::Session::new(self.ctx.clone()).ok();
                self.extra.media_failed = self.extra.media.is_none();
            }
            let media_toggle = if let Some(m) = &mut self.extra.media {
                let t = &self.tabs[p_idx];
                matches!(m.poll(t.title(), t.paused), Ok(Some(paused)) if paused != t.paused)
            } else {
                false
            };
            if media_toggle {
                if p_idx == self.active {
                    self.play_pause();
                } else {
                    self.toggle_player_pause();
                }
            }
        } else {
            self.extra.media = None;
        }
        if self
            .extra
            .click
            .is_some_and(|t| t.elapsed().as_millis() >= 260)
        {
            self.extra.click = None;
            self.play_pause();
        }
    }
}

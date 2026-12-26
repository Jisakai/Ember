use crate::{
    Backdrop,
    api::{self, Data},
    model::*,
    player::Player,
    store::{Settings, Store},
};
use anyhow::Result;
use eframe::egui::*;
use std::{
    collections::{HashSet, VecDeque},
    sync::mpsc::{self, Receiver, Sender},
    time::Instant,
};

#[derive(Default)]
pub struct Tab {
    pub deferred: bool,
    pub suppress_record: bool,
    pub id: u64,
    pub page: Page,
    pub past: Vec<Page>,
    pub future: Vec<Page>,
    pub query: String,
    pub local_query: String,
    pub data: Data,
    pub busy: bool,
    pub loading_more: bool,
    pub pos: f64,
    pub resolution: Option<u32>,
    pub paused: bool,
    pub related_error: String,
    pub recent: Vec<Item>,
    pub lists: Vec<(i64, String)>,
    pub subscribed: bool,
    pub home_stale: bool,
    pub home_exhausted: bool,
    pub channel_playlists: bool,
    pub channel_sort: usize,
    pub sort_chips: Vec<(String, String)>,
    pub playlists_params: String,
    pub subtitle_lang: Option<String>,
    pub subtitle_cues: Vec<crate::subtitles::Cue>,
    pub subtitle_loading: bool,
    pub offline_playlist: Option<crate::downloads::OfflinePlaylist>,
    checked_range: bool,
    retried_resolved: bool,
    resolved_retries: u8,
    last_resolved_retry: Option<Instant>,
    last_direct_retry: Option<Instant>,
    saved_resume: bool,
    resolving: bool,
    recovery_attempted: bool,
    backup: Option<api::Streams>,
}
impl Tab {
    pub fn title(&self) -> &str {
        if self.data.title.is_empty() || self.page == Page::Home {
            self.page.label()
        } else {
            &self.data.title
        }
    }
}
#[derive(Clone, Copy)]
pub enum Job {
    Resolver,
    RangeCheck,
    Avatars,
    Page,
    ChannelView,
    PlaylistDownload,
    Related,
    More,
    Comments,
}
type Reply = (u64, Job, Result<Data>);
type Bitmap = (u64, String, Option<ColorImage>);
type SubtitleReply = (u64, String, Result<Vec<crate::subtitles::Cue>>);

#[derive(Default)]
pub struct Spring {
    pub value: f32,
    speed: f32,
}
impl Spring {
    pub fn step(&mut self, ctx: &Context, target: f32, reduced: bool) -> f32 {
        let dt = ctx.input(|i| i.stable_dt.min(0.05));
        let offset = self.value - target;
        if reduced || (offset.abs() < 0.1 && self.speed.abs() < 1.) {
            self.value = target;
            self.speed = 0.;
            return target;
        }
        let omega = std::f32::consts::TAU / 0.33;
        let next = (self.speed + omega * offset) * dt;
        let decay = (-omega * dt).exp();
        self.value = target + (offset + next) * decay;
        self.speed = (self.speed - omega * next) * decay;
        ctx.request_repaint();
        self.value
    }
}
// A per-video lock coalesces overlapping
// recovery jobs even if the original tab is closed before resolution finishes.
type StreamSlot = std::sync::Arc<std::sync::Mutex<Option<api::Streams>>>;
// Only background workers may wait on this lock. The UI always uses try_lock.
fn resolve_slot(
    slot: &StreamSlot,
    id: &str,
    cap: u32,
    retry: bool,
    audio_lang: &str,
) -> Result<api::Streams> {
    let mut cached = slot.lock().unwrap();
    if !retry && let Some(s) = cached.as_ref() {
        let mut streams = s.clone();
        streams.select(cap);
        if streams.height <= cap {
            return Ok(streams);
        }
    }
    let streams = if retry {
        api::standard_fallback(id, cap, audio_lang)?
    } else {
        api::fallback(id, cap, audio_lang)?
    };
    *cached = Some(streams.clone());
    Ok(streams)
}
pub struct App {
    pub downloads: crate::downloads::Downloads,
    pub extra: crate::polish::Extra,
    resolved: VecDeque<(String, Instant, StreamSlot)>,
    pub ctx: Context,
    pub db: Store,
    pub prefs: Settings,
    pub backdrop: Backdrop,
    pub tabs: Vec<Tab>,
    pub active: usize,
    serial: u64,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    pub(crate) images: Sender<Bitmap>,
    results: Receiver<Bitmap>,
    subs_tx: Sender<SubtitleReply>,
    subs_rx: Receiver<SubtitleReply>,
    pub(crate) pending: HashSet<(u64, String)>,
    pub(crate) textures: VecDeque<(u64, String, Option<TextureHandle>)>,
    pub player: Option<Player>,
    pub player_tab_id: Option<u64>,
    pub miniplayer_dismissed: bool,
    pub frame: Option<TextureHandle>,
    pub wallpaper: Option<TextureHandle>,
    pub wallpaper_rx: Option<Receiver<ColorImage>>,
    pub waiting_for_frame: bool,
    keep_awake: bool,
    pub full: bool,
    pub last_volume: f32,
    pub seeking: Option<f64>,
    last_save: Instant,
    pub save_after: Option<Instant>,
    pub sidebar: Spring,
    pub indicator: Spring,
    pub name: String,
    pub flash: Option<Instant>,
    pub notice: Option<(Instant, String)>,
    pub focus: bool,
    pub save_menu: bool,
    pub confirm_clear: bool,
    pub keyword_draft: String,
    topic_offset: usize,
    pub error: Option<String>,
    pub url_text: String,
    pub playlist_drag: Option<(i64, String, String)>,
}
impl App {
    pub fn new(ctx: Context, db: Store, prefs: Settings, backdrop: Backdrop, page: Page) -> Self {
        let (tx, rx) = mpsc::channel();
        let (images, results) = mpsc::channel();
        let (subs_tx, subs_rx) = mpsc::channel();
        let width = if prefs.sidebar { 232. } else { 0. };
        let mut a = Self {
            downloads: Default::default(),
            extra: Default::default(),
            resolved: Default::default(),
            ctx,
            db,
            prefs,
            backdrop,
            tabs: vec![Tab::default()],
            active: 0,
            serial: 0,
            tx,
            rx,
            images,
            results,
            subs_tx,
            subs_rx,
            pending: Default::default(),
            textures: Default::default(),
            player: None,
            player_tab_id: None,
            miniplayer_dismissed: false,
            frame: None,
            wallpaper: None,
            wallpaper_rx: None,
            waiting_for_frame: false,
            keep_awake: false,
            full: false,
            last_volume: 0.65,
            seeking: None,
            last_save: Instant::now(),
            save_after: None,
            sidebar: Spring {
                value: width,
                speed: 0.,
            },
            indicator: Default::default(),
            name: String::new(),
            flash: None,
            notice: None,
            focus: false,
            save_menu: false,
            confirm_clear: false,
            keyword_draft: String::new(),
            topic_offset: 0,
            error: None,
            url_text: String::new(),
            playlist_drag: None,
        };
        api::set_yt_lang(&a.prefs.yt_lang);
        api::set_cookies_browser(&a.prefs.cookies_browser);
        a.load(page);
        if a.prefs.backdrop_mode() == "wallpaper" {
            a.refresh_wallpaper();
        }
        a
    }
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn current(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    pub fn player_tab_index(&self) -> Option<usize> {
        let pid = self.player_tab_id?;
        self.tabs.iter().position(|t| t.id == pid)
    }
    pub fn active_owns_player(&self) -> bool {
        self.player.is_some() && self.player_tab_id == Some(self.tab().id)
    }
    pub fn toggle_player_pause(&mut self) {
        if let Some(p_idx) = self.player_tab_index() {
            let t = &mut self.tabs[p_idx];
            if t.pos >= t.data.duration && t.data.duration > 0. {
                t.pos = 0.;
            }
            t.paused = !t.paused;
        }
    }
    pub fn stop_player(&mut self) {
        if self.extra.pip {
            self.toggle_pip();
        }
        if self.full {
            self.toggle_full();
        }
        if let Some(p_idx) = self.player_tab_index() {
            self.record_tab(p_idx);
            self.tabs[p_idx].paused = true;
        }
        self.extra.ambient = None;
        self.player = None;
        self.player_tab_id = None;
        self.frame = None;
        self.waiting_for_frame = false;
        self.miniplayer_dismissed = false;
    }
    pub fn notify(&mut self, msg: impl Into<String>) {
        self.extra.undo = None;
        self.notice = Some((Instant::now(), msg.into()));
        self.ctx.request_repaint()
    }
    pub fn check<T>(&mut self, result: Result<T>) -> Option<T> {
        match result {
            Ok(x) => Some(x),
            Err(e) => {
                self.error = Some(e.to_string());
                None
            }
        }
    }
    fn request(&self, kind: Job, task: impl FnOnce() -> Result<Data> + Send + 'static) {
        self.request_for(self.tab().id, kind, task);
    }
    fn request_for(
        &self,
        tab_id: u64,
        kind: Job,
        task: impl FnOnce() -> Result<Data> + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((tab_id, kind, task()));
            ctx.request_repaint()
        });
    }
    pub fn clear_streams(&mut self) {
        self.resolved.clear();
        self.check(self.db.clear_resume());
        for t in &mut self.tabs {
            t.backup = None;
            t.saved_resume = false;
        }
    }
    fn stream_slot(&mut self, id: &str) -> StreamSlot {
        self.resolved
            .retain(|(_, time, _)| time.elapsed().as_secs() < 1200);
        if let Some((_, _, slot)) = self.resolved.iter().find(|(key, _, _)| key == id) {
            return slot.clone();
        }
        if self.resolved.len() >= 8 {
            self.resolved.pop_front();
        }
        let slot = StreamSlot::default();
        self.resolved
            .push_back((id.to_string(), Instant::now(), slot.clone()));
        slot
    }
    // Prepare only one unfinished video. A simultaneous click shares the same
    // per-video resolver job. No media is decoded until the video is opened.
    fn prepare_resume(&mut self, id: String, position: f64, height: Option<u32>) {
        if !self.prefs.fallback || !self.prefs.remember || position < 60. {
            return;
        }
        let slot = self.stream_slot(&id);
        let limit = self.prefs.quality;
        let client = self.prefs.client.clone();
        let audio_lang = self.prefs.audio_lang.clone();
        std::thread::spawn(move || {
            let Ok(mut cached) = slot.try_lock() else {
                return;
            };
            if cached.is_some() {
                return;
            }
            let cap = if let Some(h) = height {
                h.min(limit)
            } else {
                // Libraries created by earlier releases don't have a recovery hint.
                let Ok(d) = api::watch(&id, limit, &client, None, true, &audio_lang) else {
                    return;
                };
                let Some(stream) = d.streams else { return };
                if d.duration <= 0. || !api::range_rejected(&stream, position / d.duration) {
                    return;
                }
                stream.height
            };
            if std::sync::Arc::strong_count(&slot) > 1 {
                *cached = api::fallback(&id, cap, &audio_lang).ok();
            }
        });
    }
    pub fn record(&mut self) {
        self.record_tab(self.active);
    }
    pub fn record_tab(&mut self, idx: usize) {
        let Some(t) = self.tabs.get(idx) else {
            return;
        };
        if self.prefs.remember
            && !t.suppress_record
            && let Some(i) = &t.data.video
            && t.pos > 0.
        {
            let mut entry = i.clone();
            let replacement = t
                .backup
                .as_ref()
                .or(t.data.streams.as_ref())
                .filter(|s| s.quality == "yt-dlp");
            entry.recovery_height = replacement.map(|s| s.height);
            let result = self.db.record(&entry, t.pos, t.data.duration);
            let finished = t.data.duration > 0. && t.pos >= t.data.duration * 0.95;
            if finished {
                self.db.forget_resume(&i.id);
            }
            if result.is_ok()
                && !finished
                && self.prefs.fallback
                && !t.saved_resume
                && let Some(s) = replacement
                && self.db.save_resume(&i.id, s).is_ok()
            {
                self.tabs[idx].saved_resume = true;
            }
            self.check(result);
        }
        let _ = self.db.flush_usage();
        self.last_save = Instant::now();
    }
    pub fn more_related(&mut self) {
        if let Page::Watch(id) = self.tab().page.clone() {
            self.request(Job::Related, move || api::related(&id));
        }
    }
    pub fn stop(&mut self) {
        if self.extra.pip {
            self.toggle_pip();
        }
        self.extra.click = None;
        self.extra.skip_deadline = None;
        self.extra.skip_feedback = None;
        self.seeking = None;
        self.save_menu = false;
        self.confirm_clear = false;
        if self.full {
            self.toggle_full()
        }
        if self.active_owns_player() || self.player_tab_id.is_none() {
            self.extra.ambient = None;
            self.record();
            self.player = None;
            self.player_tab_id = None;
            self.frame = None;
            self.waiting_for_frame = false;
            self.miniplayer_dismissed = false;
        }
        self.current().paused = true;
    }
    pub fn toggle_full(&mut self) {
        if self.extra.pip {
            self.toggle_pip();
            return;
        }
        self.full = !self.full;
        if self.prefs.borderless_video {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Decorations(!self.full));
            self.ctx.send_viewport_cmd(ViewportCommand::Maximized(
                self.full || self.prefs.maximized,
            ));
        } else {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Fullscreen(self.full));
        }
    }
    pub fn set_subtitle(&mut self, lang: Option<String>) {
        self.prefs.subtitle_lang = lang.clone().unwrap_or_else(|| "off".into());
        self.load_subtitle_for_tab(self.active, lang);
    }
    pub fn toggle_subtitles(&mut self) {
        let t = self.tab();
        if t.data.subtitles.is_empty() {
            return;
        }
        if t.subtitle_lang.is_some() {
            self.set_subtitle(None);
        } else {
            let pick = if self.prefs.subtitle_lang != "off"
                && t.data
                    .subtitles
                    .iter()
                    .any(|s| s.lang == self.prefs.subtitle_lang)
            {
                self.prefs.subtitle_lang.clone()
            } else {
                t.data.subtitles[0].lang.clone()
            };
            self.set_subtitle(Some(pick));
        }
    }
    fn apply_preferred_subtitle(&mut self, tab_idx: usize) {
        let pref = self.prefs.subtitle_lang.clone();
        if pref.is_empty() || pref == "off" {
            return;
        }
        if self.tabs[tab_idx]
            .data
            .subtitles
            .iter()
            .any(|s| s.lang == pref)
        {
            self.load_subtitle_for_tab(tab_idx, Some(pref));
        }
    }
    fn load_subtitle_for_tab(&mut self, tab_idx: usize, lang: Option<String>) {
        let Some(t) = self.tabs.get_mut(tab_idx) else {
            return;
        };
        t.subtitle_lang = lang.clone();
        t.subtitle_cues.clear();
        t.subtitle_loading = false;
        let Some(code) = lang else {
            return;
        };
        let Some(track) = t.data.subtitles.iter().find(|s| s.lang == code).cloned() else {
            t.subtitle_lang = None;
            return;
        };
        let id = t.id;
        t.subtitle_loading = true;
        let tx = self.subs_tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::subtitles::load_track(&track);
            let _ = tx.send((id, code, result));
            ctx.request_repaint();
        });
    }
    pub fn open_offline(
        &mut self,
        file: String,
        playlist: Option<crate::downloads::OfflinePlaylist>,
    ) {
        self.open(Page::Offline(file), false);
        self.current().offline_playlist = playlist;
    }
    pub fn jump_offline_playlist(&mut self, index: usize) {
        let Some(mut pl) = self.tab().offline_playlist.clone() else {
            return;
        };
        if index >= pl.items.len() {
            return;
        }
        pl.index = index;
        let file = pl.items[index].file.clone();
        self.open_offline(file, Some(pl));
    }
    pub fn set_quality(&mut self, resolution: Option<u32>) {
        let cap = resolution.unwrap_or(self.prefs.quality);
        let owns = self.active_owns_player();
        let t = self.current();
        t.resolution = resolution;
        if t.data.streams.as_mut().is_some_and(|s| s.select(cap)) {
            t.data.error.clear();
            t.saved_resume = false;
            if owns {
                self.player = None;
                self.player_tab_id = None;
            }
            self.seeking = None;
            self.start_seek();
        }
    }
    pub fn start_seek(&mut self) {
        let target = self.tab().pos;
        let need_resolver = self.prefs.fallback
            && (self.tab().backup.is_some() || (self.tab().resolving && target >= 15.));
        if self.active_owns_player()
            && let Some(player) = &self.player
            && (!need_resolver || player.is_buffered(target))
            && player.seek(target)
        {
            self.waiting_for_frame = true;
            self.last_save = Instant::now();
            return;
        }
        if self.active_owns_player() {
            self.player = None;
            self.player_tab_id = None;
        }
        if need_resolver {
            self.resolve_once()
        } else {
            self.start()
        }
    }
    pub fn start(&mut self) {
        self.start_for(self.active);
    }
    pub fn start_for(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if idx == self.active {
            self.extra.skip_deadline = None;
        }
        if self.tabs[idx].data.streams.is_none() {
            if idx == self.active {
                self.waiting_for_frame = false;
            }
            return;
        }
        if let Some(old) = self.player_tab_index()
            && old != idx
        {
            self.record_tab(old);
            self.tabs[old].paused = true;
            self.frame = None;
            self.extra.ambient = None;
        }
        self.waiting_for_frame = true;
        let t = &self.tabs[idx];
        if let Some(streams) = &t.data.streams {
            let tab_id = t.id;
            self.player = Some(Player::start(
                &self.ctx,
                streams.clone(),
                t.pos,
                self.prefs.volume,
                t.paused,
                t.data.duration,
            ));
            self.player_tab_id = Some(tab_id);
            if idx == self.active {
                self.miniplayer_dismissed = false;
            }
            self.last_save = Instant::now();
        }
    }
    pub fn switch(&mut self, n: usize) {
        if n == self.active {
            return;
        }
        let keep_playing = self.active_owns_player()
            && !self.tab().paused
            && (self.prefs.background_audio
                || self.prefs.background_video
                || self.prefs.miniplayer);
        if keep_playing {
            if self.extra.pip {
                self.toggle_pip();
            }
            if self.full {
                self.toggle_full();
            }
            self.extra.click = None;
            self.extra.skip_deadline = None;
            self.extra.skip_feedback = None;
            self.seeking = None;
            self.save_menu = false;
            self.confirm_clear = false;
            self.record();
        } else {
            self.stop();
        }
        self.active = n;
        if self.active_owns_player() {
            self.miniplayer_dismissed = false;
        }
        if self.tab().deferred {
            self.load(self.tab().page.clone());
            return;
        }
        self.url_text = self.tab().page.url();
        self.refresh_local();
    }
    pub fn background(&mut self, p: Page) {
        self.serial += 1;
        self.tabs.push(Tab {
            id: self.serial,
            page: p,
            deferred: true,
            ..Default::default()
        });
    }
    pub fn close(&mut self, n: usize) {
        if n == self.active
            && self.prefs.miniplayer
            && self.active_owns_player()
            && !self.tab().paused
        {
            self.miniplayer_dismissed = false;
            if self.tabs.len() == 1 {
                self.open(Page::Home, true);
            } else {
                let target = if n > 0 { n - 1 } else { 1 };
                self.switch(target);
            }
            return;
        }
        self.extra.closed.push_back(self.tabs[n].page.clone());
        if self.extra.closed.len() > 16 {
            self.extra.closed.pop_front();
        }

        let id = self.tabs[n].id;
        self.textures.retain(|x| x.0 != id);
        if self.tabs.len() == 1 {
            self.tabs[0].past.clear();
            self.tabs[0].future.clear();
            self.load(Page::Home);
            return;
        }
        if self.player_tab_id == Some(id) {
            self.stop_player();
        } else if n == self.active {
            self.stop();
        }
        self.tabs.remove(n);
        if n < self.active || self.active == self.tabs.len() {
            self.active -= 1
        }
        if self.active_owns_player() {
            self.miniplayer_dismissed = false;
        }
        if self.tab().deferred {
            self.load(self.tab().page.clone());
            return;
        }
        self.url_text = self.tab().page.url();
        self.refresh_local()
    }
    pub fn refresh_wallpaper(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.wallpaper_rx = Some(rx);
        let light = self.prefs.light;
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let im = crate::load_wallpaper_gradient(light);
            let _ = tx.send(im);
            ctx.request_repaint();
        });
    }
    pub fn open_sidebar(&mut self, p: Page, force_new: bool) {
        if matches!(p, Page::Search(..)) {
            self.focus = true;
        }
        if force_new {
            self.open(p, true);
            return;
        }
        let keep_watch_tab = matches!(self.tab().page, Page::Watch(_) | Page::Offline(_))
            && (self.prefs.sidebar_new_tab
                || (self.prefs.miniplayer && self.active_owns_player() && !self.tab().paused));
        if keep_watch_tab {
            if let Some(idx) = self
                .tabs
                .iter()
                .position(|t| std::mem::discriminant(&t.page) == std::mem::discriminant(&p))
            {
                self.switch(idx);
            } else {
                self.open(p, true);
            }
        } else {
            self.open(p, false);
        }
    }
    pub fn open(&mut self, p: Page, new: bool) {
        if new {
            self.tabs.push(Tab::default());
            self.switch(self.tabs.len() - 1)
        } else if self.tab().page != p {
            let t = self.current();
            t.past.push(t.page.clone());
            t.future.clear()
        }
        self.load(p)
    }
    pub fn travel(&mut self, back: bool) {
        let t = self.current();
        let p = if back { t.past.pop() } else { t.future.pop() };
        if let Some(p) = p {
            if back {
                t.future.push(t.page.clone())
            } else {
                t.past.push(t.page.clone())
            }
            self.load(p)
        }
    }
    pub fn invalidate_home(&mut self) {
        self.topic_offset = 0;
        for tab in &mut self.tabs {
            if tab.page == Page::Home {
                tab.home_stale = true;
            }
        }
    }
    pub fn refresh_local(&mut self) {
        if self.tab().home_stale && self.tab().page == Page::Home {
            self.load(Page::Home);
            return;
        }
        let p = self.tab().page.clone();
        if matches!(p, Page::Playlists | Page::Watch(_))
            && let Some(lists) = self.check(self.db.lists())
        {
            self.current().lists = lists
        }
        if matches!(
            p,
            Page::Subscriptions | Page::History | Page::List(..) | Page::Home
        ) && let Some(rows) = self.check(self.db.items(&p))
        {
            if p == Page::Home {
                self.current().recent = rows
            } else {
                self.current().data.items = rows
            }
        }
        self.current().subscribed = self.db.subscribed(&self.tab().data.channel_id)
    }
    pub fn load(&mut self, p: Page) {
        self.stop();
        self.serial += 1;
        let serial = self.serial;
        let old = self.tab().id;
        self.textures.retain(|x| x.0 != old);
        self.url_text = p.url();
        self.name.clear();
        self.error = None;
        let t = self.current();
        let query = if let Page::Search(q, _) = &p {
            q.clone()
        } else {
            std::mem::take(&mut t.query)
        };
        *t = Tab {
            id: serial,
            page: p.clone(),
            past: std::mem::take(&mut t.past),
            future: std::mem::take(&mut t.future),
            query,
            ..Default::default()
        };
        if let Page::Channel(_, q) = &p {
            t.local_query = q.clone()
        }
        self.refresh_local();
        self.current().busy = true;
        match p {
            Page::Offline(name) => {
                self.current().busy = false;
                let meta = self.db.offline_meta_for(&name);
                let subs = crate::downloads::local_subtitles(&name, meta.as_ref());
                let title = meta
                    .as_ref()
                    .map(|m| m.title.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| crate::downloads::display_title_from_filename(&name));
                match crate::downloads::local(&name) {
                    Ok(streams) => {
                        self.current().data.title = title;
                        self.current().data.streams = Some(streams);
                        self.current().data.subtitles = subs;
                        self.apply_preferred_subtitle(self.active);
                        self.start();
                    }
                    Err(e) => self.current().data.error = e.to_string(),
                }
            }
            Page::Watch(id) => {
                let (position, height) = if self.prefs.remember {
                    self.db.resume_point(&id)
                } else {
                    (0., None)
                };
                self.current().pos = position;
                let prefs = self.prefs.clone();
                let other = id.clone();
                let slot = prefs.fallback.then(|| self.stream_slot(&id));
                let cached = slot.as_ref().and_then(|slot| slot.try_lock().ok()?.clone());
                let sealed = if cached.is_none()
                    && prefs.fallback
                    && prefs.remember
                    && self.tab().pos > 0.
                {
                    self.db.resume_bytes(&id)
                } else {
                    None
                };
                if height.is_some() && sealed.is_none() && cached.is_none() {
                    self.prepare_resume(id.clone(), position, height);
                }
                self.request(Job::Page, move || {
                    let cached = cached
                        .or_else(|| crate::resume::open(&id, sealed.as_deref()?, prefs.quality));
                    let mut data = api::watch(
                        &id,
                        prefs.quality,
                        &prefs.client,
                        cached,
                        prefs.hide_shorts,
                        &prefs.audio_lang,
                    )?;
                    if data.video.is_some()
                        && data.streams.is_none()
                        && let Some(slot) = slot
                    {
                        data.streams = Some(resolve_slot(
                            &slot,
                            &id,
                            prefs.quality,
                            false,
                            &prefs.audio_lang,
                        )?);
                        data.error.clear();
                    }
                    Ok(data)
                });
                self.request(Job::Related, move || api::related(&other));
            }
            Page::Home => {
                if self.prefs.prepare_recent
                    && self.prefs.personalized
                    && self.prefs.remember
                    && self.prefs.fallback
                    && let Some(item) = self.tab().recent.first()
                    && self.db.resume_bytes(&item.id).is_none()
                {
                    let id = item.id.clone();
                    let (pos, height) = self.db.resume_point(&id);
                    self.prepare_resume(id, pos, height);
                }
                let mut profile = if self.prefs.personalized {
                    self.check(self.db.profile()).unwrap_or_default()
                } else {
                    Default::default()
                };
                if !self.prefs.hide_watched {
                    profile.watched.clear();
                }
                profile.boosted = self.prefs.boosted.clone();
                let topics = self.prefs.topics(self.topic_offset);
                self.topic_offset = self.topic_offset.wrapping_add(1);
                self.request(Job::Page, move || api::home(profile, topics))
            }
            Page::Search(ref q, _) if q.is_empty() => {
                self.current().busy = false;
                self.focus = true
            }
            Page::Subscriptions => {
                self.current().busy = false;
                let missing: Vec<String> = self
                    .tab()
                    .data
                    .items
                    .iter()
                    .filter(|i| i.thumb.is_empty())
                    .map(|i| i.id.clone())
                    .collect();
                if !missing.is_empty() {
                    self.request(Job::Avatars, move || api::channel_avatars(missing));
                }
            }
            Page::Search(..) | Page::Channel(..) | Page::Remote(_) => {
                self.request(Job::Page, move || api::feed(&p, ""))
            }
            _ => self.current().busy = false,
        }
    }
    pub fn select_channel_tab(&mut self, playlists: bool) {
        let Page::Channel(id, _) = self.tab().page.clone() else {
            return;
        };
        let cid = if self.tab().data.channel_id.is_empty() {
            id.clone()
        } else {
            self.tab().data.channel_id.clone()
        };
        let url = Page::Channel(id.clone(), String::new()).url();
        let params = if playlists {
            if self.tab().playlists_params.is_empty() {
                api::CHANNEL_PLAYLISTS_PARAMS.to_owned()
            } else {
                self.tab().playlists_params.clone()
            }
        } else {
            api::CHANNEL_VIDEOS_PARAMS.to_owned()
        };
        {
            let t = self.current();
            t.channel_playlists = playlists;
            if !playlists {
                t.channel_sort = 0;
            }
            t.local_query.clear();
            t.page = Page::Channel(id, String::new());
            t.busy = true;
            t.loading_more = false;
            t.data.items.clear();
            t.data.more.clear();
            t.data.error.clear();
        }
        self.request(Job::ChannelView, move || {
            api::channel_feed(&cid, &url, &params, "", "")
        });
    }
    pub fn select_channel_sort(&mut self, idx: usize) {
        let Page::Channel(id, _) = self.tab().page.clone() else {
            return;
        };
        let cid = if self.tab().data.channel_id.is_empty() {
            id.clone()
        } else {
            self.tab().data.channel_id.clone()
        };
        let url = Page::Channel(id, String::new()).url();
        let token = self
            .tab()
            .sort_chips
            .get(idx)
            .map(|(_, tok)| tok.clone())
            .unwrap_or_default();
        if idx > 0 && token.is_empty() {
            return;
        }
        {
            let t = self.current();
            t.channel_playlists = false;
            t.channel_sort = idx;
            t.busy = true;
            t.loading_more = false;
            t.data.items.clear();
            t.data.more.clear();
            t.data.error.clear();
        }
        self.request(Job::ChannelView, move || {
            api::channel_feed(&cid, &url, api::CHANNEL_VIDEOS_PARAMS, "", &token)
        });
    }
    pub fn download_playlist_items(&mut self, title: &str, items: &[Item]) {
        let videos: Vec<Item> = items
            .iter()
            .filter(|i| !i.is_channel && !i.is_playlist && i.id.len() == 11)
            .cloned()
            .collect();
        if videos.is_empty() {
            self.notify("No downloadable videos in this playlist");
            return;
        }
        let list_name = title.trim();
        let list_name = if list_name.is_empty() {
            "Playlist"
        } else {
            list_name
        };
        let Some(list_id) = self.check(self.db.find_or_create_offline_list(list_name)) else {
            return;
        };
        let cap = self.prefs.quality;
        let audio_lang = self.prefs.audio_lang.clone();
        let (queued, linked) =
            self.downloads
                .enqueue_playlist(&self.db, list_id, &videos, cap, &audio_lang);
        let msg = if queued > 0 && linked > 0 {
            format!("Queued {queued} videos (+{linked} already saved) into “{list_name}”")
        } else if queued > 0 {
            format!("Queued {queued} videos into offline list “{list_name}”")
        } else if linked > 0 {
            format!("All {linked} saved videos added to offline list “{list_name}”")
        } else {
            format!("Playlist videos are already queued for “{list_name}”")
        };
        self.notify(msg);
        self.ctx.request_repaint();
    }
    pub fn download_remote_playlist(&mut self, playlist_id: String, fallback_title: String) {
        self.notify(format!("Loading “{fallback_title}” for offline download…"));
        self.request(Job::PlaylistDownload, move || {
            let (title, items) = api::playlist_all_items(&playlist_id, 1000)?;
            Ok(Data {
                title: if title.is_empty() {
                    fallback_title
                } else {
                    title
                },
                items,
                ..Default::default()
            })
        });
    }
    pub fn more(&mut self) {
        if self.tab().loading_more || self.tab().busy {
            return;
        }
        let p = self.tab().page.clone();
        let token = self.tab().data.more.clone();
        self.current().loading_more = true;
        if matches!(p, Page::Watch(_)) {
            self.request(Job::Comments, move || api::comments(&token))
        } else if p == Page::Home && token.is_empty() {
            let mut profile = if self.prefs.personalized {
                self.check(self.db.profile()).unwrap_or_default()
            } else {
                Default::default()
            };
            if !self.prefs.hide_watched {
                profile.watched.clear();
            }
            profile.boosted = self.prefs.boosted.clone();
            let offset = self.topic_offset;
            let topics = self.prefs.topics(offset);
            self.topic_offset = self.topic_offset.wrapping_add(1);
            let mut extra_seeds = Vec::new();
            let items = &self.tab().data.items;
            if !items.is_empty() {
                let step = (items.len() / 3).max(1);
                for k in 0..3 {
                    let idx = (offset * 3 + k * step) % items.len();
                    let item = &items[idx];
                    if !item.is_channel
                        && !item.is_playlist
                        && item.id.len() == 11
                        && !extra_seeds.contains(&item.id)
                    {
                        extra_seeds.push(item.id.clone());
                    }
                }
            }
            self.request(Job::More, move || {
                api::home_more(profile, topics, extra_seeds)
            })
        } else {
            self.request(Job::More, move || api::feed(&p, &token))
        }
    }
    pub fn resolve_once(&mut self) {
        self.resolve_once_for(self.active);
    }
    pub fn resolve_once_for(&mut self, idx: usize) {
        let Some(tab_id) = self.tabs.get(idx).map(|t| t.id) else {
            return;
        };
        if self.player_tab_id == Some(tab_id) {
            self.player = None;
            self.player_tab_id = None;
        }
        let default_quality = self.prefs.quality;
        let t = &mut self.tabs[idx];
        if !t.data.error.is_empty() {
            t.paused = false;
        }
        t.data.error.clear();
        if let Some(mut streams) = t.backup.take() {
            let cap = t.resolution.unwrap_or(default_quality);
            streams.select(cap);
            t.data.streams = Some(streams);
            self.start_for(idx);
            return;
        }
        t.busy = true;
        self.prepare_recovery_for(idx);
    }
    fn prepare_recovery_for(&mut self, idx: usize) {
        let Some(t) = self.tabs.get(idx) else {
            return;
        };
        if t.resolving || t.backup.is_some() {
            return;
        }
        let Page::Watch(id) = t.page.clone() else {
            return;
        };
        let tab_id = t.id;
        // Use the user's selected quality or Auto limit so a degraded stream
        // never traps recovery at a lower resolution like 240p.
        let cap = t.resolution.unwrap_or(self.prefs.quality);
        // While direct playback is still buffered we have time for the full
        // lookup. A fast link that fails at the handoff costs a second startup.
        let full_lookup = t.retried_resolved || !t.busy;
        self.tabs[idx].resolving = true;
        let slot = self.stream_slot(&id);
        let audio_lang = self.prefs.audio_lang.clone();
        self.request_for(tab_id, Job::Resolver, move || {
            Ok(Data {
                streams: Some(resolve_slot(&slot, &id, cap, full_lookup, &audio_lang)?),
                ..Default::default()
            })
        });
    }
    fn refresh_direct_for(&mut self, idx: usize, failed_client: &str) {
        let Some(t) = self.tabs.get(idx) else {
            return;
        };
        let Page::Watch(id) = t.page.clone() else {
            return;
        };
        let tab_id = t.id;
        let cap = t
            .resolution
            .or_else(|| t.data.streams.as_ref().map(|s| s.height))
            .unwrap_or(self.prefs.quality);
        let clients = &api::CLIENTS[1..];
        let next_client = clients
            .iter()
            .position(|c| *c == failed_client)
            .map(|i| clients[(i + 1) % clients.len()])
            .unwrap_or(clients[0]);
        let hide_shorts = self.prefs.hide_shorts;
        let audio_lang = self.prefs.audio_lang.clone();
        self.tabs[idx].busy = true;
        self.tabs[idx].resolving = true;
        self.request_for(tab_id, Job::Resolver, move || {
            let d = api::watch(&id, cap, next_client, None, hide_shorts, &audio_lang)?;
            let streams = d.streams.ok_or_else(|| {
                let msg = if d.error.is_empty() {
                    "Stream refresh failed. Try yt-dlp for this video."
                } else {
                    &d.error
                };
                anyhow::anyhow!("{msg}")
            })?;
            Ok(Data {
                streams: Some(streams),
                ..Default::default()
            })
        });
    }

    fn sync_keep_awake(&mut self) {
        let want_awake = self
            .player_tab_index()
            .is_some_and(|i| self.player.is_some() && !self.tabs[i].paused);
        if want_awake != self.keep_awake {
            self.keep_awake = want_awake;
            set_keep_awake(want_awake);
        }
    }
    pub fn drain(&mut self) {
        self.sync_keep_awake();
        if let Some(rx) = &self.wallpaper_rx {
            match rx.try_recv() {
                Ok(im) => {
                    self.wallpaper = Some(self.ctx.load_texture(
                        "wallpaper-backdrop",
                        im,
                        TextureOptions::LINEAR,
                    ));
                    self.wallpaper_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.wallpaper_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(msg) = self.downloads.tick(&self.ctx, &self.db) {
            self.notify(msg);
        }
        while let Ok((id, lang, result)) = self.subs_rx.try_recv() {
            let Some(n) = self.tabs.iter().position(|t| t.id == id) else {
                continue;
            };
            let t = &mut self.tabs[n];
            if t.subtitle_lang.as_deref() != Some(lang.as_str()) {
                continue;
            }
            t.subtitle_loading = false;
            match result {
                Ok(cues) => t.subtitle_cues = cues,
                Err(_) => {
                    t.subtitle_lang = None;
                    t.subtitle_cues.clear();
                    if n == self.active {
                        self.notify("Could not load subtitles");
                    }
                }
            }
        }
        if let Some(due) = self.extra.skip_deadline {
            if due <= Instant::now() {
                self.extra.skip_deadline = None;
                if !self.tab().busy {
                    self.start_seek();
                }
            } else {
                self.ctx
                    .request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        }
        while let Ok((id, kind, result)) = self.rx.try_recv() {
            if matches!(kind, Job::PlaylistDownload) {
                match result {
                    Ok(d) => self.download_playlist_items(&d.title, &d.items),
                    Err(e) => self.notify(format!("Could not load playlist: {e}")),
                }
                continue;
            }
            let Some(n) = self.tabs.iter().position(|t| t.id == id) else {
                continue;
            };
            if matches!(kind, Job::RangeCheck) {
                if result.is_err()
                    && (n == self.active || self.player_tab_id == Some(id))
                    && self.prefs.fallback
                    && !self.tabs[n].recovery_attempted
                    && self.tabs[n]
                        .data
                        .streams
                        .as_ref()
                        .is_some_and(|s| s.quality != "yt-dlp" && s.quality != "local")
                {
                    self.tabs[n].recovery_attempted = true;
                    if self.waiting_for_frame && self.tabs[n].pos >= 15. {
                        self.resolve_once_for(n);
                    } else {
                        self.prepare_recovery_for(n);
                    }
                }
                continue;
            }
            if matches!(kind, Job::Avatars) {
                if let Ok(d) = result {
                    for item in d.items {
                        if item.thumb.is_empty() {
                            continue;
                        }
                        let _ = self.db.set_subscription_thumb(&item.id, &item.thumb);
                        for tab in &mut self.tabs {
                            if tab.page == Page::Subscriptions {
                                for existing in &mut tab.data.items {
                                    if existing.id == item.id && existing.thumb.is_empty() {
                                        existing.thumb = item.thumb.clone();
                                    }
                                }
                            }
                        }
                    }
                }
                continue;
            }
            let t = &mut self.tabs[n];
            if matches!(kind, Job::Resolver) {
                t.resolving = false;
                if !t.busy {
                    t.backup = result.ok().and_then(|d| d.streams);
                    // A seek may have started before the range rejection arrived.
                    // Don't wait for FFmpeg to exhaust retries on a broken URL.
                    if (n == self.active || self.player_tab_id == Some(id))
                        && self.waiting_for_frame
                        && t.pos >= 15.
                        && t.backup.is_some()
                        && self.prefs.fallback
                    {
                        self.resolve_once_for(n);
                    }
                    continue;
                }
            }
            if matches!(kind, Job::Page | Job::ChannelView | Job::Resolver) {
                t.busy = false
            }
            if matches!(kind, Job::More | Job::Comments) {
                t.loading_more = false
            }
            let mut d = match result {
                Ok(d) => d,
                Err(e) => {
                    if matches!(kind, Job::Related | Job::Comments) {
                        t.related_error = e.to_string()
                    } else {
                        t.data.error = e.to_string();
                        if n == self.active || self.player_tab_id == Some(id) {
                            self.waiting_for_frame = false;
                        }
                    }
                    continue;
                }
            };
            if matches!(t.page, Page::Home | Page::Watch(_)) {
                d.items.retain(|i| {
                    !self.prefs.ignored.contains(&i.id) && !self.prefs.blocked.contains(&i.owner)
                });
            }
            if matches!(
                t.page,
                Page::Home | Page::Watch(_) | Page::Search(..) | Page::Channel(..)
            ) && self.prefs.hide_watched
            {
                d.items.retain(|i| !self.db.watched(&i.id));
            }
            if self.prefs.hide_shorts {
                d.items.retain(|i| !i.short);
            }
            match kind {
                Job::RangeCheck | Job::Avatars | Job::PlaylistDownload => unreachable!(),
                Job::Resolver => {
                    t.data.streams = d.streams;
                    if n == self.active || (self.player.is_none() && !t.paused) {
                        self.start_for(n)
                    }
                }
                Job::ChannelView => {
                    if !d.sort_chips.is_empty() {
                        t.sort_chips = std::mem::take(&mut d.sort_chips);
                    }
                    if !d.playlists_params.is_empty() {
                        t.playlists_params = std::mem::take(&mut d.playlists_params);
                    }
                    t.data.items = d.items;
                    t.data.more = d.more;
                    t.data.error.clear();
                }
                Job::Page => {
                    if let Some(video) = &d.video {
                        d.channel_id = video.owner.clone();
                        d.avatar = std::mem::take(&mut t.data.avatar);
                        d.items = std::mem::take(&mut t.data.items);
                        d.more = std::mem::take(&mut t.data.more);
                        d.comments = std::mem::take(&mut t.data.comments);
                    }
                    if !d.sort_chips.is_empty() {
                        t.sort_chips = std::mem::take(&mut d.sort_chips);
                    }
                    if !d.playlists_params.is_empty() {
                        t.playlists_params = std::mem::take(&mut d.playlists_params);
                    }
                    t.subscribed = self.db.subscribed(&d.channel_id);
                    if t.subscribed && !d.channel_id.is_empty() && !d.avatar.is_empty() {
                        let _ = self.db.set_subscription_thumb(&d.channel_id, &d.avatar);
                    }
                    t.data = d;
                    let has_subs = !t.data.subtitles.is_empty();
                    let should_start = n == self.active && !t.paused && t.data.streams.is_some();
                    if has_subs {
                        self.apply_preferred_subtitle(n);
                    }
                    if should_start {
                        self.start()
                    }
                }
                Job::Related => {
                    t.data.avatar = d.avatar;
                    t.data.items = d.items;
                    t.data.more = d.more;
                    if t.subscribed && !t.data.channel_id.is_empty() && !t.data.avatar.is_empty() {
                        let _ = self
                            .db
                            .set_subscription_thumb(&t.data.channel_id, &t.data.avatar);
                    }
                }
                Job::More => {
                    let existing: HashSet<String> =
                        t.data.items.iter().map(|i| i.id.clone()).collect();
                    let before = t.data.items.len();
                    for item in d.items {
                        if !existing.contains(&item.id) {
                            t.data.items.push(item);
                        }
                    }
                    if t.page == Page::Home && t.data.items.len() == before && d.more.is_empty() {
                        t.home_exhausted = true;
                    }
                    t.data.more = d.more;
                    t.data.error.clear()
                }
                Job::Comments => {
                    t.data.comments.extend(d.comments);
                    t.data.more = d.more;
                    t.related_error.clear()
                }
            }
        }
        for index in 0..2 {
            let Ok((id, url, im)) = self.results.try_recv() else {
                break;
            };
            if index == 1 {
                self.ctx.request_repaint();
            }
            self.pending.remove(&(id, url.clone()));
            if !self.tabs.iter().any(|t| t.id == id) {
                continue;
            }
            let tex = im.map(|x| {
                self.ctx
                    .load_texture("thumbnail", x, TextureOptions::LINEAR)
            });
            if api::is_sheet(&url)
                && self
                    .textures
                    .iter()
                    .filter(|(_, u, _)| api::is_sheet(u))
                    .count()
                    >= 3
                && let Some(old) = self.textures.iter().position(|(_, u, _)| api::is_sheet(u))
            {
                self.textures.remove(old);
            }
            self.textures.push_back((id, url, tex));
            while self.textures.len() > 48
                || (self.textures.len() > 12 && self.texture_bytes() > 24 * 1024 * 1024)
            {
                self.textures.pop_front();
            }
        }
        if self.prefs.fallback
            && self.player.is_some()
            && let Some(p_idx) = self.player_tab_index()
            && !self.tabs[p_idx].checked_range
            && !self.tabs[p_idx].paused
            && self.tabs[p_idx].data.duration > 15.
            && let Some(s) = self.tabs[p_idx]
                .data
                .streams
                .clone()
                .filter(|s| s.quality != "yt-dlp" && s.quality != "local")
        {
            self.tabs[p_idx].checked_range = true;
            let tab_id = self.tabs[p_idx].id;
            let fraction = if self.waiting_for_frame && self.tabs[p_idx].pos >= 15. {
                self.tabs[p_idx].pos / self.tabs[p_idx].data.duration
            } else {
                0.75
            };
            self.request_for(tab_id, Job::RangeCheck, move || {
                anyhow::ensure!(!api::range_rejected(&s, fraction), "later range rejected");
                Ok(Data::default())
            });
        }
        if self.prefs.fallback
            && self.player.as_ref().is_some_and(Player::read_failed)
            && let Some(p_idx) = self.player_tab_index()
            && self.tabs[p_idx]
                .data
                .streams
                .as_ref()
                .is_some_and(|s| s.quality != "yt-dlp" && s.quality != "local")
            && !self.tabs[p_idx].recovery_attempted
        {
            self.tabs[p_idx].recovery_attempted = true;
            self.prepare_recovery_for(p_idx);
        }
        if self.player.is_some() {
            let Some(p_idx) = self.player_tab_index() else {
                self.player = None;
                self.player_tab_id = None;
                self.frame = None;
                self.waiting_for_frame = false;
                self.sync_keep_awake();
                return;
            };
            let is_active = p_idx == self.active;
            if !is_active
                && !self.prefs.background_audio
                && !self.prefs.background_video
                && (!self.prefs.miniplayer || self.miniplayer_dismissed)
            {
                self.stop_player();
                self.sync_keep_awake();
                return;
            }
            let show_mini = !is_active && self.prefs.miniplayer && !self.miniplayer_dismissed;
            let hide_video = !is_active && !show_mini && !self.prefs.background_video;
            let skipping_here = is_active && self.extra.skip_deadline.is_some();
            let (pos, len, im, err, done) = {
                let player = self.player.as_ref().unwrap();
                player.set_video_hidden(hide_video);
                player.poll_speed(
                    self.tabs[p_idx].paused || skipping_here,
                    self.prefs.volume,
                    self.prefs.speed,
                )
            };
            if !skipping_here {
                self.tabs[p_idx].pos = pos;
            }
            self.tabs[p_idx].data.duration = len;
            if let Some(im) = im {
                if !skipping_here {
                    self.waiting_for_frame = false;
                }
                if is_active
                    && self.prefs.ambient
                    && !self.full
                    && (self.extra.ambient.is_none() || (pos - self.extra.ambient_time).abs() > 0.5)
                {
                    let mut pixels = Vec::new();
                    for y in 0..3 {
                        for x in 0..5 {
                            pixels.push(
                                im.pixels()[((2 * y + 1) * im.resolution()[1] / 6)
                                    * im.resolution()[0]
                                    + (2 * x + 1) * im.resolution()[0] / 10],
                            );
                        }
                    }
                    self.extra.ambient = Some(self.ctx.load_texture(
                        "ambient",
                        ColorImage::new([5, 3], pixels),
                        TextureOptions::LINEAR,
                    ));
                    self.extra.ambient_time = pos;
                }
                if let Some(tex) = &mut self.frame
                    && tex.resolution() == im.resolution()
                {
                    tex.set_partial([0, 0], im, TextureOptions::LINEAR)
                } else {
                    self.frame = Some(self.ctx.load_texture("video", im, TextureOptions::LINEAR))
                }
            }
            if let Some(e) = err {
                self.waiting_for_frame = false;
                self.player = None;
                self.player_tab_id = None;
                let stream_error = ["opening media", "reading stream", "403", "Forbidden"]
                    .iter()
                    .any(|reason| e.contains(reason));
                let can_retry_resolved = self.tabs[p_idx].resolved_retries < 2
                    || self.tabs[p_idx]
                        .last_resolved_retry
                        .is_some_and(|at| at.elapsed().as_secs() >= 15);
                if can_retry_resolved
                    && self.tabs[p_idx]
                        .data
                        .streams
                        .as_ref()
                        .is_some_and(|s| s.quality == "yt-dlp")
                    && stream_error
                    && let Page::Watch(id) = self.tabs[p_idx].page.clone()
                {
                    if self.tabs[p_idx]
                        .last_resolved_retry
                        .is_some_and(|at| at.elapsed().as_secs() >= 15)
                    {
                        self.tabs[p_idx].resolved_retries = 0;
                    }
                    self.tabs[p_idx].retried_resolved = true;
                    self.tabs[p_idx].resolved_retries += 1;
                    self.tabs[p_idx].last_resolved_retry = Some(Instant::now());
                    self.tabs[p_idx].saved_resume = false;
                    self.db.forget_resume(&id);
                    self.resolved.retain(|(key, _, _)| key != &id);
                    self.resolve_once_for(p_idx);
                    self.sync_keep_awake();
                    return;
                }
                if self.prefs.fallback
                    && self.tabs[p_idx]
                        .data
                        .streams
                        .as_ref()
                        .is_some_and(|s| s.quality != "yt-dlp" && s.quality != "local")
                    && stream_error
                {
                    self.resolve_once_for(p_idx);
                    self.sync_keep_awake();
                    return;
                }
                let can_retry_direct = self.tabs[p_idx]
                    .last_direct_retry
                    .is_none_or(|at| at.elapsed().as_secs() >= 15);
                if !self.prefs.fallback
                    && can_retry_direct
                    && stream_error
                    && let Some(failed_client) = self.tabs[p_idx]
                        .data
                        .streams
                        .as_ref()
                        .filter(|s| s.quality != "yt-dlp" && s.quality != "local")
                        .map(|s| s.quality.clone())
                {
                    self.tabs[p_idx].last_direct_retry = Some(Instant::now());
                    self.refresh_direct_for(p_idx, &failed_client);
                    self.sync_keep_awake();
                    return;
                }
                self.tabs[p_idx].data.error = e;
                self.tabs[p_idx].paused = true;
            } else if done {
                self.waiting_for_frame = false;
                self.player = None;
                self.player_tab_id = None;
                self.tabs[p_idx].paused = true;
                self.tabs[p_idx].pos = len;
                self.record_tab(p_idx);
                if is_active {
                    if let Some(pl) = self.tab().offline_playlist.clone()
                        && pl.index + 1 < pl.items.len()
                    {
                        self.jump_offline_playlist(pl.index + 1);
                    } else if let Some(i) = self.extra.queue.pop_front() {
                        self.open(i.page(), false)
                    }
                }
            } else if !self.tabs[p_idx].paused && self.last_save.elapsed().as_secs() >= 5 {
                self.record_tab(p_idx)
            }
        }
        self.sync_keep_awake();
    }
    pub fn texture_bytes(&self) -> usize {
        self.textures
            .iter()
            .filter_map(|x| x.2.as_ref())
            .map(|t| t.byte_size())
            .sum()
    }
    pub fn thumb(&mut self, url: &str) -> Option<TextureHandle> {
        let id = self.tab().id;
        thumb_for(
            id,
            url,
            &mut self.textures,
            &mut self.pending,
            &self.images,
            &self.ctx,
        )
    }
}
pub(crate) fn thumb_for(
    id: u64,
    url: &str,
    textures: &mut VecDeque<(u64, String, Option<TextureHandle>)>,
    pending: &mut HashSet<(u64, String)>,
    images: &Sender<Bitmap>,
    ctx: &Context,
) -> Option<TextureHandle> {
    if url.is_empty() {
        return None;
    }
    if let Some(i) = textures.iter().position(|x| x.0 == id && x.1 == url) {
        let entry = textures.remove(i)?;
        let tex = entry.2.clone();
        textures.push_back(entry);
        return tex;
    }
    let url = url.to_string();
    let room = if api::is_sheet(&url) {
        pending.iter().filter(|(_, u)| api::is_sheet(u)).count() < 2
    } else {
        pending.len() < 8
    };
    if room && pending.insert((id, url.clone())) {
        let tx = images.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let image = api::thumbnail(&url).ok();
            let _ = tx.send((id, url, image));
            ctx.request_repaint()
        });
    }
    None
}
impl Drop for App {
    fn drop(&mut self) {
        if self.keep_awake {
            self.keep_awake = false;
            set_keep_awake(false);
        }
        if let Some(p_idx) = self.player_tab_index()
            && p_idx != self.active
        {
            self.record_tab(p_idx);
        }
        self.record();
        self.prefs.session.clear();
        if self.prefs.restore {
            self.prefs.session.push(self.tab().page.clone());
            self.prefs.session.extend(
                self.tabs
                    .iter()
                    .enumerate()
                    .filter(|(n, _)| *n != self.active)
                    .map(|(_, t)| t.page.clone())
                    .take(31),
            );
        }
        let _ = self.db.flush_usage();
        let _ = self.db.save(&self.prefs);
    }
}

#[cfg(all(windows, not(test)))]
fn set_keep_awake(awake: bool) {
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }
    let flags = if awake {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: SetThreadExecutionState is a standard Win32 per-thread power hint.
    unsafe {
        SetThreadExecutionState(flags);
    }
}

#[cfg(not(all(windows, not(test))))]
fn set_keep_awake(_awake: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_replies_are_scoped_to_their_tab_and_load() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ember-replies-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut app = App::new(
            Context::default(),
            Store::open(&dir)?,
            Settings::default(),
            Backdrop::Solid,
            Page::History,
        );
        let owner = || Data {
            avatar: "picture".into(),
            ..Default::default()
        };
        let details = || Data {
            video: Some(Item {
                id: "test".into(),
                owner: "creator".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        for owner_first in [true, false] {
            app.load(Page::History);
            let id = app.tab().id;
            app.current().page = Page::Watch("test".into());
            let mut replies = [(Job::Related, owner()), (Job::Page, details())];
            if !owner_first {
                replies.reverse();
            }
            for (job, data) in replies {
                app.tx.send((id, job, Ok(data))).unwrap();
            }
            app.drain();
            assert_eq!(app.tab().data.avatar, "picture");
            assert_eq!(app.tab().data.channel_id, "creator");
            // A speculative reply must not interrupt remaining direct frames.
            let backup = Data {
                streams: Some(api::Streams {
                    quality: "yt-dlp".into(),
                    height: 720,
                    choices: Default::default(),
                    video: String::new(),
                    audio: None,
                }),
                ..Default::default()
            };
            app.current().resolving = true;
            app.tx.send((id, Job::Resolver, Ok(backup))).unwrap();
            app.drain();
            assert!(app.tab().backup.is_some() && !app.tab().resolving);
            assert!(app.player.is_none() && app.tab().data.streams.is_none());
            app.prefs.remember = false;
            app.current().pos = 25.;
            app.current().data.duration = 100.;
            app.load(Page::History);
            app.tx.send((id, Job::Related, Ok(owner()))).unwrap();
            app.drain();
            assert!(app.tab().data.avatar.is_empty() && app.tab().backup.is_none());
            assert!(app.db.items(&Page::History)?.is_empty());
        }
        drop(app);
        for name in ["library.sqlite3", "settings.json"] {
            std::fs::remove_file(dir.join(name))?;
        }
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}

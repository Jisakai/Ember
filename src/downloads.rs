use crate::{
    model::Item,
    store::{OfflineMeta, Store},
    style::{ACCENT, Palette, bold, card, cover, elide, med, reg, rim, txt},
};
use eframe::egui::*;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct OfflinePlaylistItem {
    pub file: String,
    pub title: String,
    pub channel: String,
    pub duration: String,
    pub thumb_key: String,
}

#[derive(Clone, Debug)]
pub struct OfflinePlaylist {
    pub list_id: i64,
    pub list_name: String,
    pub items: Vec<OfflinePlaylistItem>,
    pub index: usize,
}

pub enum DownloadAction {
    Play {
        file: String,
        playlist: Option<OfflinePlaylist>,
    },
    Notify(String),
}

enum AssetUpdate {
    Meta(OfflineMeta),
    Toast(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum DownloadsView {
    #[default]
    Lists,
    All,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Job {
    item: Item,
    cap: u32,
    audio_lang: String,
    #[serde(default)]
    attempt: u8,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    auto_list: Option<i64>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedQueue {
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    jobs: Vec<Job>,
}

struct Active {
    job: Job,
    child: Child,
    events: Receiver<String>,
    errors: Receiver<String>,
    err_thread: Option<std::thread::JoinHandle<()>>,
    status: String,
    last_error: String,
    cancelled: bool,
    paused_requeue: bool,
}

impl Drop for Active {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

pub struct Downloads {
    queue: VecDeque<Job>,
    active: Option<Active>,
    failed: Vec<Job>,
    files: Vec<PathBuf>,
    loaded: bool,
    queue_loaded: bool,
    paused: bool,
    error: Option<String>,
    asset_tx: Sender<AssetUpdate>,
    asset_rx: Receiver<AssetUpdate>,
    backfill_attempted: HashSet<String>,
    view: DownloadsView,
    selected_list: Option<i64>,
    new_list_name: String,
    renaming_list: Option<i64>,
    rename_draft: String,
    confirm_delete_list: Option<i64>,
    dragging: Option<(String, String)>,
    dragging_list: Option<(i64, String)>,
    select_mode: bool,
    selected_files: HashSet<String>,
    confirm_delete_files: Vec<String>,
}

impl Default for Downloads {
    fn default() -> Self {
        let (asset_tx, asset_rx) = channel();
        Self {
            queue: VecDeque::new(),
            active: None,
            failed: Vec::new(),
            files: Vec::new(),
            loaded: false,
            queue_loaded: false,
            paused: false,
            error: None,
            asset_tx,
            asset_rx,
            backfill_attempted: HashSet::new(),
            view: DownloadsView::Lists,
            selected_list: None,
            new_list_name: String::new(),
            renaming_list: None,
            rename_draft: String::new(),
            confirm_delete_list: None,
            dragging: None,
            dragging_list: None,
            select_mode: false,
            selected_files: HashSet::new(),
            confirm_delete_files: Vec::new(),
        }
    }
}

fn is_program_files(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .any(|pf| {
            let pf = pf.to_string_lossy().to_ascii_lowercase();
            !pf.is_empty() && lower.starts_with(&pf)
        })
}

pub fn folder() -> anyhow::Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && !is_program_files(dir)
    {
        return Ok(dir.join("Downloads"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return Ok(PathBuf::from(local).join("Ember").join("Downloads"));
    }
    let dirs = directories::UserDirs::new()
        .ok_or_else(|| anyhow::anyhow!("Windows profile unavailable"))?;
    Ok(dirs.home_dir().join("Ember").join("Downloads"))
}

pub fn video_id_from_filename(file_name: &str) -> Option<String> {
    let stem = Path::new(file_name).file_stem()?.to_str()?;
    let open = stem.rfind('[')?;
    let rest = &stem[open + 1..];
    let id = rest.strip_suffix(']')?;
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| id.to_owned())
}

pub fn display_title_from_filename(file_name: &str) -> String {
    let stem = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.to_owned());
    if let Some(id) = video_id_from_filename(file_name) {
        let suffix = format!(" [{id}]");
        if let Some(stripped) = stem.strip_suffix(&suffix)
            && !stripped.trim().is_empty()
        {
            return stripped.trim().to_owned();
        }
    }
    stem
}

pub fn local_thumb_key(
    downloads_dir: &Path,
    file_name: &str,
    meta: Option<&OfflineMeta>,
) -> String {
    if let Some(m) = meta
        && !m.thumb_path.is_empty()
        && Path::new(&m.thumb_path).is_file()
    {
        return format!("local://{}", m.thumb_path);
    }
    let video_id = meta
        .map(|m| m.video_id.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| video_id_from_filename(file_name));
    if let Some(id) = video_id {
        let candidate = downloads_dir.join(".meta").join(format!("{id}.jpg"));
        if candidate.is_file() {
            return format!("local://{}", candidate.display());
        }
    }
    String::new()
}

pub fn local_subtitles(
    file_name: &str,
    meta: Option<&OfflineMeta>,
) -> Vec<crate::subtitles::Track> {
    let mut tracks = Vec::new();
    if let Some(m) = meta {
        for (lang, path_str, auto) in [
            ("en", &m.sub_en, m.sub_en_auto),
            ("tr", &m.sub_tr, m.sub_tr_auto),
        ] {
            if !path_str.is_empty() {
                let p = PathBuf::from(path_str);
                if p.is_file() {
                    tracks.push(crate::subtitles::Track {
                        lang: lang.to_owned(),
                        label: crate::subtitles::track_label(lang, auto),
                        auto,
                        source: crate::subtitles::TrackSource::File(p),
                    });
                }
            }
        }
    }
    if let Ok(dir) = folder() {
        let video_id = meta
            .map(|m| m.video_id.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| video_id_from_filename(file_name))
            .unwrap_or_default();
        for discovered in crate::subtitles::discover_local_tracks(&dir, file_name, &video_id) {
            if !tracks.iter().any(|t| t.lang == discovered.lang) {
                tracks.push(discovered);
            }
        }
    }
    tracks
}

fn scan(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut files = vec![];
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if e.file_type()?.is_file()
            && e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("mp4"))
        {
            files.push((e.metadata()?.modified().ok(), e.path()));
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(files.into_iter().map(|x| x.1).collect())
}

fn find_saved_file(files: &[PathBuf], id: &str) -> Option<String> {
    let suffix = format!("[{id}]");
    files.iter().find_map(|p| {
        p.file_stem()
            .is_some_and(|s| s.to_string_lossy().ends_with(&suffix))
            .then(|| p.file_name()?.to_str().map(str::to_owned))
            .flatten()
    })
}

fn saved(files: &[PathBuf], id: &str) -> bool {
    find_saved_file(files, id).is_some()
}

fn save_thumbnail_for_id(meta_dir: &Path, id: &str, preferred_url: &str) -> String {
    let dest = meta_dir.join(format!("{id}.jpg"));
    if dest.is_file() {
        return dest.to_string_lossy().into_owned();
    }
    let fallback_hq = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
    let fallback_mq = format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg");
    let mut urls: Vec<&str> = Vec::new();
    if !preferred_url.is_empty() {
        urls.push(preferred_url);
    }
    urls.push(&fallback_hq);
    urls.push(&fallback_mq);
    for url in urls {
        if crate::api::download_thumbnail_file(url, &dest).is_ok() {
            return dest.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn clean_ytdlp_error(line: &str) -> Option<String> {
    let s = line.trim();
    let rest = s.strip_prefix("ERROR:")?.trim();
    let stripped = if let Some(after_tag) = rest.strip_prefix('[')
        && let Some((_, body)) = after_tag.split_once(": ")
    {
        body.trim()
    } else {
        rest
    };
    let clean = stripped.trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

// Read child stdout/stderr as raw bytes and decode lossily so non-UTF-8 console
// output (e.g. cp1254 Turkish titles) never terminates the reader and closes
// the pipe on yt-dlp (which surfaces as `[Errno 22] Invalid argument` on Windows).
fn read_lossy_lines<R: std::io::Read>(reader: R, mut on_line: impl FnMut(&str) -> bool) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf);
                if !on_line(text.trim_end_matches(['\r', '\n'])) {
                    break;
                }
            }
        }
    }
}

fn cleanup_partial_for_id(dir: &Path, id: &str) {
    let partial = dir.join(".partial");
    let needle = format!("[{id}]");
    let Ok(entries) = fs::read_dir(&partial) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().contains(&needle) {
            let path = entry.path();
            if let Ok(meta) = fs::metadata(&path) {
                crate::usage::add_download(meta.len());
            }
            let _ = fs::remove_file(path);
        }
    }
}

fn launch(job: &Job, dir: &Path, bin: &Path, ctx: &Context) -> anyhow::Result<Active> {
    let id = &job.item.id;
    anyhow::ensure!(
        id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "Invalid video ID"
    );
    fs::create_dir_all(dir)?;
    if job.attempt > 0 {
        // Clear any leftover .part files for this video so retries don't send
        // stale byte ranges that YouTube's CDN rejects with HTTP 403.
        cleanup_partial_for_id(dir, id);
    }
    let cap = job.cap;
    let audio_m4a = crate::api::ytdlp_audio_selector(&job.audio_lang, true);
    let audio_any = crate::api::ytdlp_audio_selector(&job.audio_lang, false);
    let format = format!(
        "bv[height<={cap}][ext=mp4][vcodec^=avc1]+({audio_m4a})/bv[height<={cap}][ext=mp4]+({audio_m4a})/bv[height<={cap}]+({audio_any})/b[height<={cap}][ext=mp4]/b[height<={cap}]/b"
    );
    let mut cmd = Command::new(bin.join("resolver/yt-dlp.exe"));
    cmd.current_dir(bin)
        .creation_flags(0x08000000)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8:replace")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-cache-dir",
            "--no-playlist",
            "--no-overwrites",
            "--no-simulate",
            "--no-warnings",
            "--newline",
            "--progress",
            "--progress-template",
            "download:%(progress._percent_str)s",
            "--ffmpeg-location",
        ])
        .arg(bin)
        .args([
            "--js-runtimes",
            "node",
            "--socket-timeout",
            "15",
            "--retries",
            "8",
            "--extractor-retries",
            "5",
            "--fragment-retries",
            "8",
            "--retry-sleep",
            "http:2",
            "--retry-sleep",
            "extractor:2",
            "--retry-sleep",
            "fragment:2",
            "--match-filter",
            "!is_live",
            "--windows-filenames",
            "--merge-output-format",
            "mp4",
        ]);
    if let Some(browser) = crate::api::cookies_browser() {
        cmd.args(["--cookies-from-browser", browser]);
    }
    if job.attempt == 1 {
        // 2nd pass: switch to visionos/web_safari which avoids TVHTML5 audio 403s/resets.
        // Stale partials from attempt 0 were already cleaned above, so yt-dlp can still
        // resume mid-stream if a transient TCP 10054 reset occurs during this attempt.
        cmd.args([
            "--extractor-args",
            "youtube:player_client=visionos,web_safari",
        ]);
    } else if job.attempt >= 2 {
        // 3rd pass: include mweb progressive fallback with longer backoff.
        cmd.args([
            "--retry-sleep",
            "http:3",
            "--extractor-args",
            "youtube:player_client=mweb,web_safari",
        ]);
    }
    let mut child = cmd
        .arg("-P")
        .arg(dir)
        .arg("-P")
        .arg(format!("temp:{}", dir.join(".partial").display()))
        .args([
            "-o",
            "%(title).92B [%(id)s].%(ext)s",
            "-f",
            &format,
            &format!("https://www.youtube.com/watch?v={id}"),
        ])
        .spawn()?;
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let (tx, events) = channel();
    let (err_tx, errors) = channel();
    let ctx_out = ctx.clone();
    std::thread::spawn(move || {
        let mut track = "Video";
        read_lossy_lines(out, |line| {
            let s = line.trim();
            if s.starts_with("[download] Destination:") {
                track = if s.ends_with(".m4a")
                    || s.ends_with(".opus")
                    || s.ends_with(".aac")
                    || s.ends_with(".ogg")
                {
                    "Audio"
                } else {
                    "Video"
                };
            }
            let msg = if let Some(p) = s.strip_suffix('%').and_then(|p| p.parse::<f32>().ok()) {
                format!("{track}  {p:.1}%")
            } else if s.starts_with("[Merger]") || s.starts_with("[Fixup") {
                "Combining audio and video…".into()
            } else {
                return true;
            };
            if tx.send(msg).is_err() {
                return false;
            }
            ctx_out.request_repaint_after(Duration::from_millis(150));
            true
        });
        ctx_out.request_repaint();
    });
    let ctx_err = ctx.clone();
    let err_thread = std::thread::spawn(move || {
        let mut saw_error = false;
        let mut fallback = String::new();
        read_lossy_lines(err, |line| {
            if let Some(msg) = clean_ytdlp_error(line) {
                saw_error = true;
                let _ = err_tx.send(msg);
                ctx_err.request_repaint();
            } else {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with("WARNING:") {
                    fallback = trimmed.to_owned();
                }
            }
            true
        });
        if !saw_error && !fallback.is_empty() {
            let _ = err_tx.send(fallback);
            ctx_err.request_repaint();
        }
    });
    let status = match job.attempt {
        0 => "Preparing…".into(),
        1 => "Retrying with alternate client…".into(),
        _ => "Retrying with fallback stream…".into(),
    };
    Ok(Active {
        job: job.clone(),
        child,
        events,
        errors,
        err_thread: Some(err_thread),
        status,
        last_error: String::new(),
        cancelled: false,
        paused_requeue: false,
    })
}

fn save_queue_to(path: &Path, paused: bool, jobs: &[Job]) {
    if jobs.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = SavedQueue {
        paused,
        jobs: jobs.to_vec(),
    };
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

fn load_queue_from(path: &Path) -> Option<SavedQueue> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

impl Drop for Downloads {
    fn drop(&mut self) {
        #[cfg(not(test))]
        {
            if let Ok(dir) = folder() {
                let mut jobs = Vec::new();
                if let Some(a) = &self.active
                    && !a.cancelled
                {
                    let mut j = a.job.clone();
                    j.attempt = 0;
                    j.reason.clear();
                    jobs.push(j);
                }
                jobs.extend(self.queue.iter().cloned());
                // Persist pending downloads as paused so reopening Ember lets the user resume cleanly.
                let path = dir.join(".meta").join("queue.json");
                save_queue_to(&path, true, &jobs);
            }
        }
    }
}

impl Downloads {
    fn save_queue(&self) {
        #[cfg(not(test))]
        {
            if let Ok(dir) = folder() {
                let mut jobs = Vec::new();
                if let Some(a) = &self.active
                    && !a.cancelled
                {
                    let mut j = a.job.clone();
                    j.attempt = 0;
                    j.reason.clear();
                    jobs.push(j);
                }
                jobs.extend(self.queue.iter().cloned());
                let path = dir.join(".meta").join("queue.json");
                save_queue_to(&path, self.paused, &jobs);
            }
        }
    }

    fn load_saved_queue(&mut self, db: &Store) {
        if self.queue_loaded {
            return;
        }
        self.queue_loaded = true;
        #[cfg(not(test))]
        {
            let Ok(dir) = folder() else {
                return;
            };
            let path = dir.join(".meta").join("queue.json");
            let Some(saved) = load_queue_from(&path) else {
                return;
            };
            self.refresh();
            for mut j in saved.jobs {
                if j.item.id.len() != 11 {
                    continue;
                }
                if let Some(existing) = find_saved_file(&self.files, &j.item.id) {
                    if let Some(lid) = j.auto_list {
                        let _ = db.add_to_offline_list(lid, &existing);
                    }
                    continue;
                }
                if self.queue.iter().any(|q| q.item.id == j.item.id) {
                    continue;
                }
                j.attempt = 0;
                j.reason.clear();
                self.queue.push_back(j);
            }
            if !self.queue.is_empty() {
                self.paused = saved.paused;
            } else {
                let _ = fs::remove_file(&path);
            }
        }
        #[cfg(test)]
        let _ = db;
    }

    fn refresh(&mut self) {
        self.loaded = true;
        match folder().and_then(|p| Ok(scan(&p)?)) {
            Ok(files) => {
                self.files = files;
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn spawn_assets_fetch(&self, ctx: &Context, item: Item, file_name: String, notify_subs: bool) {
        let Ok(dir) = folder() else {
            return;
        };
        let tx = self.asset_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let meta_dir = dir.join(".meta");
            let thumb_path = save_thumbnail_for_id(&meta_dir, &item.id, &item.thumb);
            let subs = crate::subtitles::download_offline_subtitles(&item.id, &meta_dir);
            let meta = OfflineMeta {
                file: file_name,
                video_id: item.id,
                title: item.title,
                channel: item.channel,
                duration: item.duration,
                thumb_path,
                sub_en: subs.en_path.clone(),
                sub_en_auto: subs.en_auto,
                sub_tr: subs.tr_path.clone(),
                sub_tr_auto: subs.tr_auto,
            };
            let _ = tx.send(AssetUpdate::Meta(meta));
            if notify_subs {
                let msg = match (!subs.en_path.is_empty(), !subs.tr_path.is_empty()) {
                    (true, true) => "Saved English & Turkish subtitles",
                    (true, false) => "Saved English subtitles",
                    (false, true) => "Saved Turkish subtitles",
                    (false, false) => "No English or Turkish subtitles available",
                };
                let _ = tx.send(AssetUpdate::Toast(msg.into()));
            }
            ctx.request_repaint();
        });
    }

    fn spawn_thumb_backfill(
        &mut self,
        ctx: &Context,
        file_name: &str,
        existing: Option<&OfflineMeta>,
    ) {
        if self.backfill_attempted.contains(file_name) {
            return;
        }
        let Some(video_id) = existing
            .map(|m| m.video_id.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| video_id_from_filename(file_name))
        else {
            return;
        };
        let Ok(dir) = folder() else {
            return;
        };
        if dir.join(".meta").join(format!("{video_id}.jpg")).is_file() {
            return;
        }
        self.backfill_attempted.insert(file_name.to_owned());
        let mut meta = existing.cloned().unwrap_or_else(|| OfflineMeta {
            file: file_name.to_owned(),
            video_id: video_id.clone(),
            title: display_title_from_filename(file_name),
            ..Default::default()
        });
        meta.video_id = video_id.clone();
        let tx = self.asset_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let meta_dir = dir.join(".meta");
            let thumb_path = save_thumbnail_for_id(&meta_dir, &video_id, "");
            if !thumb_path.is_empty() {
                meta.thumb_path = thumb_path;
                let _ = tx.send(AssetUpdate::Meta(meta));
                ctx.request_repaint();
            }
        });
    }

    pub fn enqueue(&mut self, item: &Item, cap: u32, audio_lang: &str) -> &'static str {
        self.refresh();
        if saved(&self.files, &item.id) {
            return "Already saved in Downloads";
        }
        if self
            .active
            .iter()
            .map(|a| &a.job)
            .chain(&self.queue)
            .any(|j| j.item.id == item.id)
        {
            return "Already queued";
        }
        self.failed.retain(|j| j.item.id != item.id);
        self.queue.push_back(Job {
            item: item.clone(),
            cap,
            audio_lang: audio_lang.to_owned(),
            attempt: 0,
            reason: String::new(),
            auto_list: None,
        });
        self.paused = false;
        self.save_queue();
        "Added to Downloads"
    }

    pub fn enqueue_playlist(
        &mut self,
        db: &Store,
        list_id: i64,
        items: &[Item],
        cap: u32,
        audio_lang: &str,
    ) -> (usize, usize) {
        self.refresh();
        let mut queued = 0usize;
        let mut linked = 0usize;
        for item in items {
            if item.id.len() != 11 || item.is_channel || item.is_playlist {
                continue;
            }
            if let Some(existing) = find_saved_file(&self.files, &item.id) {
                if db.add_to_offline_list(list_id, &existing).unwrap_or(false) {
                    linked += 1;
                }
                continue;
            }
            if let Some(active) = &mut self.active
                && active.job.item.id == item.id
            {
                if active.job.auto_list.is_none() {
                    active.job.auto_list = Some(list_id);
                }
                continue;
            }
            if let Some(existing_job) = self.queue.iter_mut().find(|j| j.item.id == item.id) {
                if existing_job.auto_list.is_none() {
                    existing_job.auto_list = Some(list_id);
                }
                continue;
            }
            self.failed.retain(|j| j.item.id != item.id);
            self.queue.push_back(Job {
                item: item.clone(),
                cap,
                audio_lang: audio_lang.to_owned(),
                attempt: 0,
                reason: String::new(),
                auto_list: Some(list_id),
            });
            queued += 1;
        }
        if queued > 0 {
            self.paused = false;
            self.save_queue();
        }
        (queued, linked)
    }

    pub fn pause(&mut self) {
        self.paused = true;
        if let Some(a) = &mut self.active
            && !a.cancelled
            && !a.paused_requeue
            && !a.status.starts_with("Combining")
        {
            a.paused_requeue = a.child.kill().is_ok();
        }
        self.save_queue();
    }

    pub fn resume(&mut self) {
        self.paused = false;
        self.save_queue();
    }

    pub fn cancel_playlist(&mut self, list_id: i64) -> usize {
        let before = self.queue.len();
        self.queue.retain(|j| j.auto_list != Some(list_id));
        let mut removed = before - self.queue.len();
        if let Some(a) = &mut self.active
            && a.job.auto_list == Some(list_id)
            && !a.cancelled
            && !a.status.starts_with("Combining")
        {
            a.paused_requeue = false;
            a.cancelled = a.child.kill().is_ok();
            if a.cancelled {
                removed += 1;
            }
        }
        if self.queue.is_empty() && self.active.is_none() {
            self.paused = false;
        }
        self.save_queue();
        removed
    }

    pub fn cancel_all(&mut self) -> usize {
        let mut removed = self.queue.len();
        self.queue.clear();
        if let Some(a) = &mut self.active
            && !a.cancelled
            && !a.status.starts_with("Combining")
        {
            a.paused_requeue = false;
            a.cancelled = a.child.kill().is_ok();
            if a.cancelled {
                removed += 1;
            }
        }
        self.paused = false;
        self.save_queue();
        removed
    }

    pub fn tick(&mut self, ctx: &Context, db: &Store) -> Option<String> {
        self.load_saved_queue(db);
        let mut toast = None;
        while let Ok(update) = self.asset_rx.try_recv() {
            match update {
                AssetUpdate::Meta(meta) => {
                    let _ = db.save_offline_meta(&meta);
                }
                AssetUpdate::Toast(msg) => {
                    toast = Some(msg);
                }
            }
        }
        if let Some(a) = &mut self.active {
            ctx.request_repaint_after(Duration::from_millis(350));
            if let Some(s) = a.events.try_iter().last() {
                a.status = s;
            }
            if let Some(e) = a.errors.try_iter().last() {
                a.last_error = e;
            }
            let ok = match a.child.try_wait() {
                Ok(None) => return toast,
                Ok(Some(s)) => s.success(),
                Err(_) => false,
            };
            let mut a = self.active.take().unwrap();
            if let Some(handle) = a.err_thread.take() {
                let _ = handle.join();
            }
            if let Some(e) = a.errors.try_iter().last() {
                a.last_error = e;
            }
            self.refresh();
            if a.paused_requeue {
                let mut requeued = a.job.clone();
                requeued.attempt = 0;
                requeued.reason.clear();
                self.queue.push_front(requeued);
                self.save_queue();
                return Some("Downloads paused — click Resume anytime".into());
            }
            if a.cancelled {
                self.save_queue();
                return Some("Download cancelled".into());
            }
            if ok && let Some(file_name) = find_saved_file(&self.files, &a.job.item.id) {
                if let Some(saved_path) = self
                    .files
                    .iter()
                    .find(|p| p.file_name().and_then(|s| s.to_str()) == Some(file_name.as_str()))
                    && let Ok(meta) = fs::metadata(saved_path)
                {
                    crate::usage::add_download(meta.len());
                }
                // Save initial metadata immediately and fetch thumbnail + EN/TR subtitles in background.
                let _ = db.save_offline_meta(&OfflineMeta {
                    file: file_name.clone(),
                    video_id: a.job.item.id.clone(),
                    title: a.job.item.title.clone(),
                    channel: a.job.item.channel.clone(),
                    duration: a.job.item.duration.clone(),
                    ..Default::default()
                });
                if let Some(list_id) = a.job.auto_list {
                    let _ = db.add_to_offline_list(list_id, &file_name);
                }
                self.spawn_assets_fetch(ctx, a.job.item.clone(), file_name, false);
                self.save_queue();
                return Some("Saved to Downloads".into());
            }
            if a.last_error.is_empty() && ok {
                a.last_error = "Download skipped or MP4 not created".into();
            }
            let err_lower = a.last_error.to_ascii_lowercase();
            let unrecoverable = err_lower.contains("sign in")
                || err_lower.contains("private video")
                || err_lower.contains("video unavailable")
                || err_lower.contains("members-only")
                || err_lower.contains("could not copy")
                || err_lower.contains("dpapi");
            if a.job.attempt < 2 && !unrecoverable {
                let mut retry = a.job.clone();
                retry.attempt += 1;
                self.queue.push_front(retry);
                self.save_queue();
                ctx.request_repaint();
                return toast;
            }
            let mut failed_job = a.job.clone();
            failed_job.reason = a.last_error.clone();
            self.failed.push(failed_job);
            self.save_queue();
            return Some("Download failed · Open Downloads for details".into());
        }
        if !self.paused
            && let Some(mut j) = self.queue.pop_front()
        {
            ctx.request_repaint();
            let start = || -> anyhow::Result<Active> {
                let dir = folder()?;
                let exe = std::env::current_exe()?;
                launch(&j, &dir, exe.parent().unwrap(), ctx)
            };
            match start() {
                Ok(a) => {
                    self.active = Some(a);
                    self.save_queue();
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    j.reason = e.to_string();
                    self.failed.push(j);
                    self.save_queue();
                    return Some("Could not start download".into());
                }
            }
        }
        toast
    }

    fn open(&mut self, path: &Path) {
        let result = Command::new("explorer.exe").arg(path).spawn();
        if let Err(e) = result {
            self.error = Some(e.to_string());
        }
    }

    fn reveal(&mut self, path: &Path) {
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let raw = resolved.to_string_lossy();
        let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        if let Err(e) = Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{clean}\""))
            .spawn()
        {
            self.error = Some(e.to_string());
        }
    }

    fn delete_files(&mut self, db: &Store, files: &[String]) -> (usize, Option<String>) {
        let Ok(dir) = folder() else {
            return (0, Some("Could not locate Downloads folder".into()));
        };
        let meta_dir = dir.join(".meta");
        let mut deleted = 0usize;
        let mut last_err = None;
        for file in files {
            let path = dir.join(file);
            let meta = db.offline_meta_for(file);
            let vid = meta
                .as_ref()
                .map(|m| m.video_id.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| video_id_from_filename(file));
            if path.exists()
                && let Err(e) = fs::remove_file(&path)
            {
                last_err = Some(e.to_string());
                continue;
            }
            if let Some(m) = &meta {
                for sidecar in [&m.thumb_path, &m.sub_en, &m.sub_tr] {
                    if !sidecar.is_empty() {
                        let _ = fs::remove_file(sidecar);
                    }
                }
            }
            if let Some(id) = vid {
                for name in [
                    format!("{id}.jpg"),
                    format!("{id}.en.vtt"),
                    format!("{id}.en.auto.vtt"),
                    format!("{id}.tr.vtt"),
                    format!("{id}.tr.auto.vtt"),
                ] {
                    let _ = fs::remove_file(meta_dir.join(name));
                }
            }
            let _ = db.delete_offline_file(file);
            self.selected_files.remove(file);
            deleted += 1;
        }
        self.refresh();
        (deleted, last_err)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        db: &Store,
        mut thumb: impl FnMut(&str) -> Option<TextureHandle>,
    ) -> Option<DownloadAction> {
        if !self.loaded {
            self.refresh();
        }
        let colors = Palette::for_ui(ui);
        let mut action: Option<DownloadAction> = None;
        let lists = db.offline_lists().unwrap_or_default();
        let memberships = db.offline_list_memberships().unwrap_or_default();
        let meta_map = db.offline_meta_map().unwrap_or_default();
        let downloads_dir = folder().unwrap_or_default();

        if let Some(sel) = self.selected_list
            && !lists.iter().any(|(id, _)| *id == sel)
        {
            self.selected_list = None;
        }

        // Map filename -> PathBuf for quick existence lookup.
        let file_paths: HashMap<String, PathBuf> = self
            .files
            .iter()
            .filter_map(|p| Some((p.file_name()?.to_str()?.to_owned(), p.clone())))
            .collect();

        // Top toolbar: Open folder, Refresh, New list creation.
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open folder").clicked() {
                match folder().and_then(|dir| {
                    fs::create_dir_all(&dir)?;
                    Ok(dir)
                }) {
                    Ok(dir) => self.open(&dir),
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            if ui.button("Refresh").clicked() {
                self.refresh();
            }
            ui.colored_label(colors.muted, "MP4  ·  Ember / Downloads");
            ui.add_space(8.);
            let enter = ui
                .add(
                    TextEdit::singleline(&mut self.new_list_name)
                        .id(Id::unique("new-offline-list"))
                        .hint_text("New list (e.g. DevVideos)…")
                        .desired_width(180.),
                )
                .lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            if (ui
                .add_enabled(
                    !self.new_list_name.trim().is_empty(),
                    Button::new("+ Create list"),
                )
                .clicked()
                || enter)
                && !self.new_list_name.trim().is_empty()
            {
                let name = self.new_list_name.trim().to_owned();
                match db.create_offline_list(&name) {
                    Ok(id) => {
                        self.view = DownloadsView::Lists;
                        self.selected_list = Some(id);
                        self.new_list_name.clear();
                        action = Some(DownloadAction::Notify(format!("Created list {name}")));
                    }
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
        });
        ui.add_space(8.);

        // Primary 2-tab top switcher: Lists (organization view) & All Downloads.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8., 6.);
            for (v, label) in [
                (DownloadsView::Lists, format!("Lists  ({})", lists.len())),
                (
                    DownloadsView::All,
                    format!("All Downloads  ({})", self.files.len()),
                ),
            ] {
                let active_tab = self.view == v;
                let btn = ui.add(
                    Button::new(txt(
                        &label,
                        14.,
                        if active_tab {
                            colors.white
                        } else {
                            colors.body
                        },
                    ))
                    .corner_radius(16)
                    .fill(if active_tab {
                        colors.active
                    } else {
                        colors.tile
                    })
                    .stroke(Stroke::new(
                        1.,
                        if active_tab { ACCENT } else { colors.line },
                    )),
                );
                if btn.clicked() {
                    self.view = v;
                    self.selected_list = None;
                    self.confirm_delete_list = None;
                    self.renaming_list = None;
                    self.select_mode = false;
                    self.selected_files.clear();
                    self.confirm_delete_files.clear();
                }
            }
            if !self.files.is_empty()
                && (self.view == DownloadsView::All || self.selected_list.is_some())
            {
                ui.add_space(6.);
                let label = if self.select_mode { "Done" } else { "Select" };
                if ui
                    .button(txt(
                        label,
                        13.5,
                        if self.select_mode {
                            ACCENT
                        } else {
                            colors.body
                        },
                    ))
                    .on_hover_text("Select multiple downloaded videos to delete")
                    .clicked()
                {
                    self.select_mode = !self.select_mode;
                    if !self.select_mode {
                        self.selected_files.clear();
                        self.confirm_delete_files.clear();
                    }
                }
            }
        });
        ui.add_space(10.);

        if let Some(e) = &self.error {
            ui.colored_label(Color32::LIGHT_RED, e);
            ui.add_space(6.);
        }

        // Active / queued / failed download status + bulk playlist cancel controls.
        let mut pending_playlists: Vec<(i64, String, usize)> = Vec::new();
        let mut add_pl_count = |list_id: i64| {
            if let Some(entry) = pending_playlists
                .iter_mut()
                .find(|(id, _, _)| *id == list_id)
            {
                entry.2 += 1;
            } else {
                let name = lists
                    .iter()
                    .find(|(id, _)| *id == list_id)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| "Playlist".to_owned());
                pending_playlists.push((list_id, name, 1));
            }
        };
        if let Some(a) = &self.active
            && !a.cancelled
            && let Some(lid) = a.job.auto_list
        {
            add_pl_count(lid);
        }
        for j in &self.queue {
            if let Some(lid) = j.auto_list {
                add_pl_count(lid);
            }
        }
        let active_count = usize::from(self.active.as_ref().is_some_and(|a| !a.cancelled));
        let total_pending = active_count + self.queue.len();
        let mut pause_req = false;
        let mut resume_req = false;
        let mut cancel_pl_req: Option<(i64, String)> = None;
        let mut cancel_all_req = false;
        let mut retry_all_failed = false;
        let mut dismiss_all_failed = false;
        if total_pending > 0 || self.failed.len() >= 2 {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                if total_pending > 0 {
                    if self.paused {
                        ui.label(txt(
                            &format!("Paused  ·  {total_pending} queued"),
                            13.,
                            ACCENT,
                        ));
                        if ui
                            .button(txt(
                                &format!("▶ Resume downloads ({total_pending})"),
                                13.5,
                                ACCENT,
                            ))
                            .on_hover_text("Continue downloading remaining videos")
                            .clicked()
                        {
                            resume_req = true;
                        }
                    } else {
                        ui.label(txt(
                            &format!(
                                "Queue  ·  {active_count} active, {} queued",
                                self.queue.len()
                            ),
                            13.,
                            colors.muted,
                        ));
                        if ui
                            .button("Pause downloads")
                            .on_hover_text(
                                "Stop downloading for now and resume later (saved even if you close Ember)",
                            )
                            .clicked()
                        {
                            pause_req = true;
                        }
                    }
                }
                for (lid, name, count) in &pending_playlists {
                    if ui
                        .button(txt(
                            &format!("Cancel playlist “{name}” ({count})"),
                            13.5,
                            ACCENT,
                        ))
                        .on_hover_text("Cancel all remaining downloads in this playlist")
                        .clicked()
                    {
                        cancel_pl_req = Some((*lid, name.clone()));
                    }
                }
                if total_pending >= 2
                    && (pending_playlists.len() != 1 || pending_playlists[0].2 < total_pending)
                    && ui
                        .button(txt(&format!("Cancel all ({total_pending})"), 13.5, ACCENT))
                        .clicked()
                {
                    cancel_all_req = true;
                }
                if self.failed.len() >= 2 {
                    if ui
                        .button(format!("Retry all failed ({})", self.failed.len()))
                        .clicked()
                    {
                        retry_all_failed = true;
                    }
                    if ui.button("Dismiss all failed").clicked() {
                        dismiss_all_failed = true;
                    }
                }
            });
            ui.add_space(6.);
        }
        if pause_req {
            self.pause();
            action = Some(DownloadAction::Notify(
                "Downloads paused — click Resume anytime".into(),
            ));
        } else if resume_req {
            self.resume();
            ui.ctx().request_repaint();
            action = Some(DownloadAction::Notify("Resuming downloads…".into()));
        } else if let Some((lid, name)) = cancel_pl_req {
            let n = self.cancel_playlist(lid);
            action = Some(DownloadAction::Notify(format!(
                "Cancelled playlist download “{name}” ({n})"
            )));
        } else if cancel_all_req {
            let n = self.cancel_all();
            action = Some(DownloadAction::Notify(format!("Cancelled {n} downloads")));
        }
        if retry_all_failed {
            let failed = std::mem::take(&mut self.failed);
            for mut j in failed {
                j.attempt = 0;
                j.reason.clear();
                self.queue.push_back(j);
            }
            self.paused = false;
            self.save_queue();
            ui.ctx().request_repaint();
        } else if dismiss_all_failed {
            self.failed.clear();
        }
        let mut active_pause = false;
        if let Some(a) = &mut self.active {
            card(ui).show(ui, |ui| {
                ui.strong(&a.job.item.title);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&a.status);
                    if !self.paused
                        && ui
                            .add_enabled(!a.cancelled && !a.paused_requeue, Button::new("Pause"))
                            .on_hover_text("Stop for now and resume later")
                            .clicked()
                    {
                        active_pause = true;
                    }
                    if ui
                        .add_enabled(
                            !a.cancelled && !a.status.starts_with("Combining"),
                            Button::new("Cancel"),
                        )
                        .clicked()
                    {
                        a.paused_requeue = false;
                        a.cancelled = a.child.kill().is_ok();
                    }
                });
            });
            ui.add_space(6.);
        }
        if active_pause {
            self.pause();
            action = Some(DownloadAction::Notify(
                "Downloads paused — click Resume anytime".into(),
            ));
        }
        let queue_before = self.queue.len();
        let show_queue_rows = |ui: &mut Ui, queue: &mut VecDeque<Job>| {
            queue.retain(|j| {
                ui.horizontal(|ui| {
                    let keep = !ui.button("Cancel").clicked();
                    ui.label(format!("Queued · up to {}p", j.cap));
                    ui.add(Label::new(&j.item.title).truncate());
                    keep
                })
                .inner
            });
        };
        if self.queue.len() > 5 {
            ScrollArea::vertical()
                .id_salt("download-queue-scroll")
                .max_height(210.)
                .show(ui, |ui| show_queue_rows(ui, &mut self.queue));
            ui.add_space(6.);
        } else if !self.queue.is_empty() {
            show_queue_rows(ui, &mut self.queue);
            ui.add_space(6.);
        }
        if self.queue.len() != queue_before {
            if self.queue.is_empty() && self.active.is_none() {
                self.paused = false;
            }
            self.save_queue();
        }
        let show_failed_rows =
            |ui: &mut Ui, failed: &mut Vec<Job>, queue: &mut VecDeque<Job>, muted: Color32| {
                failed.retain(|j| {
                    ui.horizontal(|ui| {
                        if ui.button("Retry").clicked() {
                            let mut retry = j.clone();
                            retry.attempt = 0;
                            retry.reason.clear();
                            queue.push_back(retry);
                            ui.ctx().request_repaint();
                            return false;
                        }
                        let keep = !ui.button("Dismiss").clicked();
                        ui.colored_label(Color32::LIGHT_RED, "Failed");
                        ui.add(Label::new(&j.item.title).truncate());
                        if !j.reason.is_empty() {
                            ui.add(
                                Label::new(txt(&format!("·  {}", j.reason), 12.5, muted))
                                    .truncate(),
                            )
                            .on_hover_text(&j.reason);
                        }
                        keep
                    })
                    .inner
                });
            };
        if self.failed.len() > 5 {
            ScrollArea::vertical()
                .id_salt("download-failed-scroll")
                .max_height(180.)
                .show(ui, |ui| {
                    show_failed_rows(ui, &mut self.failed, &mut self.queue, colors.muted)
                });
            ui.add_space(6.);
        } else if !self.failed.is_empty() {
            show_failed_rows(ui, &mut self.failed, &mut self.queue, colors.muted);
            ui.add_space(6.);
        }

        // Helper to build an OfflinePlaylist snapshot for a given custom list.
        let make_playlist = |list_id: i64, start_index: usize| -> Option<OfflinePlaylist> {
            let list_name = lists
                .iter()
                .find(|(id, _)| *id == list_id)
                .map(|(_, n)| n.clone())?;
            let files: Vec<String> = memberships
                .get(&list_id)?
                .iter()
                .filter(|f| file_paths.contains_key(*f))
                .cloned()
                .collect();
            if files.is_empty() {
                return None;
            }
            let items = files
                .into_iter()
                .map(|file| {
                    let meta = meta_map.get(&file);
                    let title = meta
                        .map(|m| m.title.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| display_title_from_filename(&file));
                    let channel = meta.map(|m| m.channel.clone()).unwrap_or_default();
                    let duration = meta.map(|m| m.duration.clone()).unwrap_or_default();
                    let thumb_key = local_thumb_key(&downloads_dir, &file, meta);
                    OfflinePlaylistItem {
                        file,
                        title,
                        channel,
                        duration,
                        thumb_key,
                    }
                })
                .collect::<Vec<_>>();
            let index = start_index.min(items.len().saturating_sub(1));
            Some(OfflinePlaylist {
                list_id,
                list_name,
                items,
                index,
            })
        };

        let mut drop_target: Option<(i64, String)> = None;
        let mut play_list_id: Option<i64> = None;
        let pointer_pos = ui.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
        let dragging_active = self.dragging.is_some();

        // Main Lists organization view (YouTube-style playlist cards with cover preview & count).
        if self.view == DownloadsView::Lists && self.selected_list.is_none() {
            if lists.is_empty() {
                ui.add_space(14.);
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(txt(
                        "Organize your offline downloads into lists (like DevVideos or Flights).",
                        14.5,
                        colors.white,
                    ));
                    ui.add_space(4.);
                    ui.label(txt(
                        "Create a list above, or download any YouTube playlist to automatically create an offline list.",
                        13.,
                        colors.muted,
                    ));
                    if !self.files.is_empty() {
                        ui.add_space(8.);
                        if ui
                            .button(format!("View All Downloads ({})", self.files.len()))
                            .clicked()
                        {
                            self.view = DownloadsView::All;
                        }
                    }
                });
                return action;
            }
            let gap = 18.;
            let cols = (((ui.available_width() + gap) / 278.).floor() as usize).clamp(1, 7);
            let width = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).floor();
            let thumb_h = width * 9. / 16.;
            let stack_pad = 10.;
            let row_height = stack_pad + thumb_h + 76.;
            let mut backfilled = 0;
            let mut list_reorder_target: Option<usize> = None;
            let dragging_list_active = self.dragging_list.is_some();

            for (row_idx, chunk) in lists.chunks(cols).enumerate() {
                let (area, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
                if !ui.is_rect_visible(area) {
                    continue;
                }
                for (col_idx, (list_id, list_name)) in chunk.iter().enumerate() {
                    let global_idx = row_idx * cols + col_idx;
                    let pos = area.min + vec2((width + gap) * col_idx as f32, 0.);
                    let card_rect =
                        Rect::from_min_size(pos, vec2(width, stack_pad + thumb_h + 62.));
                    if !ui.is_rect_visible(card_rect) {
                        continue;
                    }
                    let list_files: Vec<&String> = memberships
                        .get(list_id)
                        .map(|v| v.iter().filter(|f| file_paths.contains_key(*f)).collect())
                        .unwrap_or_default();
                    let count = list_files.len();
                    let cover_key = list_files
                        .first()
                        .copied()
                        .map(|file| {
                            let meta = meta_map.get(file);
                            let key = local_thumb_key(&downloads_dir, file, meta);
                            if key.is_empty() && backfilled < 4 {
                                self.spawn_thumb_backfill(ui.ctx(), file, meta);
                                backfilled += 1;
                            }
                            key
                        })
                        .unwrap_or_default();

                    let res = ui
                        .interact(
                            card_rect,
                            ui.scope_id()
                                .with(("offline-list-card", row_idx, col_idx, list_id)),
                            Sense::click_and_drag(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);

                    if res.dragged() {
                        let delta = ui.input(|i| {
                            i.pointer
                                .press_origin()
                                .zip(i.pointer.interact_pos())
                                .map(|(a, b)| a.distance(b))
                                .unwrap_or(0.)
                        });
                        if delta > 6. && self.dragging_list.is_none() {
                            self.dragging_list = Some((*list_id, list_name.clone()));
                        }
                    }

                    let is_dragged_list = self
                        .dragging_list
                        .as_ref()
                        .is_some_and(|(id, _)| id == list_id);
                    let p = ui.painter();
                    if res.hovered() || res.is_pointer_button_down_on() || is_dragged_list {
                        p.rect_filled(
                            card_rect.expand(6.),
                            12,
                            if is_dragged_list || res.is_pointer_button_down_on() {
                                colors.active
                            } else {
                                colors.hover
                            },
                        );
                    }
                    if dragging_list_active
                        && !is_dragged_list
                        && let Some(pt) = pointer_pos
                        && card_rect.expand(6.).contains(pt)
                    {
                        let after = pt.x > card_rect.center().x;
                        list_reorder_target = Some(if after { global_idx + 1 } else { global_idx });
                        let x = if after {
                            card_rect.right() + 5.
                        } else {
                            card_rect.left() - 5.
                        };
                        p.line_segment(
                            [pos2(x, card_rect.top()), pos2(x, card_rect.bottom())],
                            Stroke::new(3., ACCENT),
                        );
                    }
                    // Stacked YouTube-style playlist top layers above the thumbnail.
                    let image =
                        Rect::from_min_size(pos + vec2(0., stack_pad), vec2(width, thumb_h));
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(image.left() + 14., image.top() - 8.),
                            pos2(image.right() - 14., image.top() - 2.),
                        ),
                        4,
                        colors.line,
                    );
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(image.left() + 7., image.top() - 4.),
                            pos2(image.right() - 7., image.top() + 2.),
                        ),
                        6,
                        colors.active,
                    );
                    p.rect_filled(image, 8, colors.tile);
                    if !cover_key.is_empty()
                        && let Some(tex) = thumb(&cover_key)
                    {
                        cover(ui, &tex, image, 8);
                    } else {
                        let c = image.center();
                        p.circle_filled(c, 22., Color32::from_black_alpha(110));
                        for dy in [-6., 0., 6.] {
                            p.line_segment(
                                [c + vec2(-9., dy), c + vec2(9., dy)],
                                Stroke::new(2., Color32::WHITE),
                            );
                        }
                    }
                    rim(p, image, 8, res.hovered() || res.context_menu_opened());

                    // Bottom-right count badge (e.g. "≡  5 videos").
                    let count_text = if count == 1 {
                        "≡  1 video".to_owned()
                    } else {
                        format!("≡  {count} videos")
                    };
                    let g = p.layout_no_wrap(count_text, med(12.), Color32::WHITE);
                    let bpos = image.right_bottom() - g.size() - vec2(11., 8.);
                    p.rect_filled(
                        Rect::from_min_size(bpos, g.size()).expand2(vec2(6., 3.)),
                        4,
                        Color32::from_black_alpha(210),
                    );
                    p.galley(bpos, g, Color32::WHITE);

                    // List name & subtitle.
                    elide(
                        ui,
                        Rect::from_min_size(
                            pos + vec2(2., stack_pad + thumb_h + 10.),
                            vec2(width - 4., 21.),
                        ),
                        list_name,
                        bold(15.),
                        colors.white,
                    );
                    let sub = if count == 0 {
                        "Empty list · Drag to reorder"
                    } else {
                        "Offline list · Drag to reorder"
                    };
                    elide(
                        ui,
                        Rect::from_min_size(
                            pos + vec2(2., stack_pad + thumb_h + 34.),
                            vec2(width - 4., 17.),
                        ),
                        sub,
                        reg(12.5),
                        colors.muted,
                    );

                    if res.clicked() && self.dragging_list.is_none() {
                        self.selected_list = Some(*list_id);
                        self.confirm_delete_list = None;
                    }
                    res.context_menu(|ui| {
                        ui.set_min_width(160.);
                        if ui.button("Open list").clicked() {
                            self.selected_list = Some(*list_id);
                            self.confirm_delete_list = None;
                            ui.close();
                        }
                        if count > 0 && ui.button("Play all").clicked() {
                            play_list_id = Some(*list_id);
                            ui.close();
                        }
                        if ui.button("Rename list").clicked() {
                            self.selected_list = Some(*list_id);
                            self.renaming_list = Some(*list_id);
                            self.rename_draft = list_name.clone();
                            ui.close();
                        }
                        if ui.button(txt("Delete list", 14., ACCENT)).clicked() {
                            self.selected_list = Some(*list_id);
                            self.confirm_delete_list = Some(*list_id);
                            ui.close();
                        }
                    });
                }
            }
            if let Some((drag_id, drag_name)) = self.dragging_list.clone() {
                if let Some(pt) = pointer_pos {
                    Area::new(Id::unique("offline-list-drag-ghost"))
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
                                    let hint = if let Some(idx) = list_reorder_target {
                                        format!("Move list to position #{}", idx + 1)
                                    } else {
                                        "Drag over another list to reorder".into()
                                    };
                                    ui.label(txt(&drag_name, 13., colors.white));
                                    ui.label(txt(&hint, 11.5, ACCENT));
                                });
                        });
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.dragging_list = None;
                    if let Some(mut target_idx) = list_reorder_target {
                        if let Some(from) = lists.iter().position(|(id, _)| *id == drag_id)
                            && from < target_idx
                        {
                            target_idx = target_idx.saturating_sub(1);
                        }
                        if let Err(e) = db.reorder_offline_list(drag_id, target_idx) {
                            self.error = Some(e.to_string());
                        }
                    }
                } else {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                }
            }
            if let Some(pid) = play_list_id
                && let Some(pl) = make_playlist(pid, 0)
            {
                let file = pl.items[0].file.clone();
                action = Some(DownloadAction::Play {
                    file,
                    playlist: Some(pl),
                });
            }
            return action;
        }

        // In All Downloads view, always show the user's lists row as quick chips & drag-and-drop targets!
        if self.view == DownloadsView::All && !lists.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                ui.label(txt("Your lists:", 13., colors.muted));
                for (id, name) in &lists {
                    let count = memberships
                        .get(id)
                        .map(|v| v.iter().filter(|f| file_paths.contains_key(*f)).count())
                        .unwrap_or(0);
                    let label = format!("{name}  ({count})");
                    let btn = ui.add(
                        Button::new(txt(&label, 13., colors.body))
                            .corner_radius(16)
                            .fill(colors.tile)
                            .stroke(Stroke::new(
                                if dragging_active { 1.5 } else { 1. },
                                if dragging_active {
                                    Color32::from_rgba_unmultiplied(230, 25, 36, 150)
                                } else {
                                    colors.line
                                },
                            )),
                    );
                    let drop_hover = dragging_active
                        && pointer_pos.is_some_and(|pt| btn.rect.expand(4.).contains(pt));
                    if drop_hover {
                        ui.painter().rect_stroke(
                            btn.rect.expand(2.),
                            18,
                            Stroke::new(2., ACCENT),
                            StrokeKind::Outside,
                        );
                        drop_target = Some((*id, name.clone()));
                    }
                    if btn.clicked() {
                        self.view = DownloadsView::Lists;
                        self.selected_list = Some(*id);
                        self.confirm_delete_list = None;
                    }
                    btn.context_menu(|ui| {
                        ui.set_min_width(150.);
                        if count > 0 && ui.button("Play list").clicked() {
                            play_list_id = Some(*id);
                            ui.close();
                        }
                        if ui.button("Rename list").clicked() {
                            self.view = DownloadsView::Lists;
                            self.selected_list = Some(*id);
                            self.renaming_list = Some(*id);
                            self.rename_draft = name.clone();
                            ui.close();
                        }
                        if ui.button(txt("Delete list", 14., ACCENT)).clicked() {
                            self.view = DownloadsView::Lists;
                            self.selected_list = Some(*id);
                            self.confirm_delete_list = Some(*id);
                            ui.close();
                        }
                    });
                }
            });
            if dragging_active {
                ui.add_space(4.);
                ui.label(txt(
                    "Drop on a list above to add this video (files are not duplicated).",
                    12.5,
                    colors.muted,
                ));
            }
            ui.add_space(10.);
        }

        // Build the ordered list of visible filenames for the active view.
        let visible_files: Vec<String> = if let Some(list_id) = self.selected_list {
            memberships
                .get(&list_id)
                .map(|v| {
                    v.iter()
                        .filter(|f| file_paths.contains_key(*f))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        } else {
            self.files
                .iter()
                .filter_map(|p| Some(p.file_name()?.to_str()?.to_owned()))
                .collect()
        };

        if let Some(pid) = play_list_id
            && let Some(pl) = make_playlist(pid, 0)
        {
            let file = pl.items[0].file.clone();
            action = Some(DownloadAction::Play {
                file,
                playlist: Some(pl),
            });
        }

        // Custom list management header bar (Back to Lists, Play all, Rename, Delete).
        if let Some(list_id) = self.selected_list
            && let Some((_, list_name)) = lists.iter().find(|(id, _)| *id == list_id)
        {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("← Lists").clicked() {
                        self.selected_list = None;
                        self.renaming_list = None;
                        self.confirm_delete_list = None;
                    }
                    if self.renaming_list == Some(list_id) {
                        let enter = ui
                            .add(
                                TextEdit::singleline(&mut self.rename_draft)
                                    .id(Id::unique("rename-offline-list"))
                                    .desired_width(220.),
                            )
                            .lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter));
                        if ui.button("Save").clicked() || enter {
                            let next = self.rename_draft.trim().to_owned();
                            if !next.is_empty() {
                                match db.rename_offline_list(list_id, &next) {
                                    Ok(()) => {
                                        self.renaming_list = None;
                                        action = Some(DownloadAction::Notify(format!(
                                            "Renamed list to {next}"
                                        )));
                                    }
                                    Err(e) => self.error = Some(e.to_string()),
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            self.renaming_list = None;
                        }
                    } else {
                        ui.label(txt(
                            &format!("{list_name}  ·  {} video(s)", visible_files.len()),
                            15.,
                            colors.white,
                        ));
                        if !visible_files.is_empty()
                            && ui.button(txt("▶ Play all", 14., ACCENT)).clicked()
                            && let Some(pl) = make_playlist(list_id, 0)
                        {
                            let file = pl.items[0].file.clone();
                            action = Some(DownloadAction::Play {
                                file,
                                playlist: Some(pl),
                            });
                        }
                        if ui.button("Rename").clicked() {
                            self.renaming_list = Some(list_id);
                            self.rename_draft = list_name.clone();
                        }
                        if self.confirm_delete_list == Some(list_id) {
                            ui.label(txt(
                                "Delete list? (MP4 files stay in Downloads)",
                                13.,
                                colors.muted,
                            ));
                            if ui.button(txt("Confirm delete", 14., ACCENT)).clicked() {
                                match db.delete_offline_list(list_id) {
                                    Ok(()) => {
                                        self.selected_list = None;
                                        self.confirm_delete_list = None;
                                        action = Some(DownloadAction::Notify(format!(
                                            "Deleted list {list_name}"
                                        )));
                                    }
                                    Err(e) => self.error = Some(e.to_string()),
                                }
                            }
                            if ui.button("Cancel").clicked() {
                                self.confirm_delete_list = None;
                            }
                        } else if ui.button("Delete list").clicked() {
                            self.confirm_delete_list = Some(list_id);
                        }
                    }
                });
            });
            ui.add_space(10.);
        }

        if visible_files.is_empty()
            && self.queue.is_empty()
            && self.active.is_none()
            && self.failed.is_empty()
        {
            ui.add_space(20.);
            let empty = if self.selected_list.is_some() {
                "This list is empty. Drag downloaded videos onto its tab above, or right-click a video and choose Add to list."
            } else {
                "Select Download under a video or right-click a video card to save it here."
            };
            ui.label(txt(empty, 14., colors.muted));
            return action;
        }

        if self.select_mode && (self.view == DownloadsView::All || self.selected_list.is_some()) {
            let visible_set: HashSet<&str> = visible_files.iter().map(String::as_str).collect();
            self.selected_files
                .retain(|f| visible_set.contains(f.as_str()));
            let count = self.selected_files.len();
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(txt(&format!("{count} selected"), 14., colors.white));
                    if ui.button("Select all").clicked() {
                        for f in &visible_files {
                            self.selected_files.insert(f.clone());
                        }
                    }
                    if count > 0 && ui.button("Clear").clicked() {
                        self.selected_files.clear();
                        self.confirm_delete_files.clear();
                    }
                    if ui
                        .add_enabled(
                            count > 0,
                            Button::new(txt(&format!("Delete selected ({count})"), 14., ACCENT)),
                        )
                        .clicked()
                    {
                        self.confirm_delete_files = self.selected_files.iter().cloned().collect();
                    }
                    if ui.button("Done").clicked() {
                        self.select_mode = false;
                        self.selected_files.clear();
                        self.confirm_delete_files.clear();
                    }
                });
            });
            ui.add_space(8.);
        }

        // Responsive card grid with local thumbnails & drag-and-drop.
        let gap = 18.;
        let cols = (((ui.available_width() + gap) / 278.).floor() as usize).clamp(1, 7);
        let width = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).floor();
        let thumb_h = width * 9. / 16.;
        let row_height = thumb_h + 106.;

        let mut list_edit: Option<(i64, String, i64)> = None;
        let mut reorder_target: Option<usize> = None;
        let mut toggle_membership: Option<(i64, String, String, bool)> = None;
        let mut fetch_subs_for: Option<(String, String, String)> = None;
        let mut reveal_path: Option<PathBuf> = None;
        let mut delete_req: Option<String> = None;

        // Backfill missing local thumbnails lazily (max 4 per frame to stay light).
        let mut backfilled = 0;

        for (row_idx, chunk) in visible_files.chunks(cols).enumerate() {
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
            if !ui.is_rect_visible(area) {
                continue;
            }
            for (col_idx, file) in chunk.iter().enumerate() {
                let global_idx = row_idx * cols + col_idx;
                let pos = area.min + vec2((width + gap) * col_idx as f32, 0.);
                let card_rect = Rect::from_min_size(pos, vec2(width, thumb_h + 90.));
                if !ui.is_rect_visible(card_rect) {
                    continue;
                }
                let meta = meta_map.get(file);
                let title = meta
                    .map(|m| m.title.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| display_title_from_filename(file));
                let channel = meta.map(|m| m.channel.as_str()).unwrap_or("");
                let duration = meta.map(|m| m.duration.as_str()).unwrap_or("");
                let thumb_key = local_thumb_key(&downloads_dir, file, meta);
                if thumb_key.is_empty() && backfilled < 4 {
                    self.spawn_thumb_backfill(ui.ctx(), file, meta);
                    backfilled += 1;
                }
                let local_subs = local_subtitles(file, meta);
                let file_lists: Vec<String> = lists
                    .iter()
                    .filter(|(lid, _)| {
                        memberships
                            .get(lid)
                            .is_some_and(|v| v.iter().any(|x| x == file))
                    })
                    .map(|(_, n)| n.clone())
                    .collect();

                let res = ui
                    .interact(
                        card_rect,
                        ui.scope_id().with(("offline-card", row_idx, col_idx, file)),
                        if self.select_mode {
                            Sense::click()
                        } else {
                            Sense::click_and_drag()
                        },
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);

                if !self.select_mode && res.dragged() {
                    let delta = ui.input(|i| {
                        i.pointer
                            .press_origin()
                            .zip(i.pointer.interact_pos())
                            .map(|(a, b)| a.distance(b))
                            .unwrap_or(0.)
                    });
                    if delta > 6. && self.dragging.is_none() {
                        self.dragging = Some((file.clone(), title.clone()));
                    }
                }

                let p = ui.painter();
                let is_dragged = self.dragging.as_ref().is_some_and(|(f, _)| f == file);
                let is_selected = self.select_mode && self.selected_files.contains(file);
                if res.hovered() || res.is_pointer_button_down_on() || is_dragged || is_selected {
                    p.rect_filled(
                        card_rect.expand(6.),
                        12,
                        if is_dragged || is_selected || res.is_pointer_button_down_on() {
                            colors.active
                        } else {
                            colors.hover
                        },
                    );
                }
                if is_selected {
                    p.rect_stroke(
                        card_rect.expand(6.),
                        12,
                        Stroke::new(2., ACCENT),
                        StrokeKind::Inside,
                    );
                }
                if self.selected_list.is_some()
                    && dragging_active
                    && !is_dragged
                    && let Some(pt) = pointer_pos
                    && card_rect.expand(6.).contains(pt)
                {
                    let after = pt.x > card_rect.center().x;
                    reorder_target = Some(if after { global_idx + 1 } else { global_idx });
                    let x = if after {
                        card_rect.right() + 5.
                    } else {
                        card_rect.left() - 5.
                    };
                    p.line_segment(
                        [pos2(x, card_rect.top()), pos2(x, card_rect.bottom())],
                        Stroke::new(3., ACCENT),
                    );
                }
                let image = Rect::from_min_size(pos, vec2(width, thumb_h));
                p.rect_filled(image, 8, colors.tile);
                if !thumb_key.is_empty()
                    && let Some(tex) = thumb(&thumb_key)
                {
                    cover(ui, &tex, image, 8);
                } else {
                    // Clean local placeholder when thumbnail is unavailable offline.
                    p.circle_filled(image.center(), 20., Color32::from_black_alpha(120));
                    p.add(Shape::convex_polygon(
                        vec![
                            image.center() + vec2(-5., -8.),
                            image.center() + vec2(9., 0.),
                            image.center() + vec2(-5., 8.),
                        ],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                }
                rim(p, image, 8, res.hovered() || res.context_menu_opened());

                if self.select_mode {
                    let c = image.left_top() + vec2(18., 18.);
                    p.circle_filled(
                        c,
                        11.,
                        if is_selected {
                            ACCENT
                        } else {
                            Color32::from_black_alpha(165)
                        },
                    );
                    p.circle_stroke(c, 11., Stroke::new(1.5, Color32::WHITE));
                    if is_selected {
                        p.line_segment(
                            [c + vec2(-4.5, 0.5), c + vec2(-1.2, 3.8)],
                            Stroke::new(2., Color32::WHITE),
                        );
                        p.line_segment(
                            [c + vec2(-1.2, 3.8), c + vec2(5., -3.5)],
                            Stroke::new(2., Color32::WHITE),
                        );
                    }
                }

                // CC badge if local EN/TR subtitles exist.
                if !local_subs.is_empty() {
                    let cc_text = local_subs
                        .iter()
                        .map(|t| t.lang.to_ascii_uppercase())
                        .collect::<Vec<_>>()
                        .join("/");
                    let cc_badge = format!("CC {cc_text}");
                    let g = p.layout_no_wrap(cc_badge, bold(10.5), Color32::WHITE);
                    let badge_pos = image.left_bottom() + vec2(8., -(g.size().y + 10.));
                    p.rect_filled(
                        Rect::from_min_size(badge_pos, g.size()).expand2(vec2(5., 2.5)),
                        4,
                        Color32::from_black_alpha(205),
                    );
                    p.galley(badge_pos, g, Color32::WHITE);
                }
                // Duration badge.
                if !duration.is_empty() {
                    let g = p.layout_no_wrap(duration.to_owned(), med(12.), Color32::WHITE);
                    let dpos = image.right_bottom() - g.size() - vec2(11., 8.);
                    p.rect_filled(
                        Rect::from_min_size(dpos, g.size()).expand2(vec2(5., 3.)),
                        4,
                        Color32::from_black_alpha(205),
                    );
                    p.galley(dpos, g, Color32::WHITE);
                }

                // Title (2-line clamp) + channel / list tags.
                let mut job =
                    text::LayoutJob::simple(title.clone(), bold(14.5), colors.white, width - 4.);
                job.wrap.max_rows = 2;
                job.wrap.break_anywhere = true;
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                let sub_y = thumb_h + 10. + galley.size().y + 5.;
                p.galley(pos + vec2(2., thumb_h + 10.), galley, colors.white);

                let subtitle_line = if !channel.is_empty() && !file_lists.is_empty() {
                    format!("{channel}  ·  {}", file_lists.join(", "))
                } else if !file_lists.is_empty() {
                    file_lists.join(" · ")
                } else if !channel.is_empty() {
                    channel.to_owned()
                } else {
                    "Offline MP4".into()
                };
                elide(
                    ui,
                    Rect::from_min_size(pos + vec2(2., sub_y), vec2(width - 4., 17.)),
                    &subtitle_line,
                    reg(12.5),
                    colors.muted,
                );

                // Context menu: Play, Add/Move to list, Download subtitles, Show in folder, Delete.
                res.context_menu(|ui| {
                    ui.set_min_width(195.);
                    let play_label = if self.selected_list.is_some() {
                        "Play list from here"
                    } else {
                        "Play offline"
                    };
                    if ui.button(play_label).clicked() {
                        let pl = self
                            .selected_list
                            .and_then(|lid| make_playlist(lid, global_idx));
                        action = Some(DownloadAction::Play {
                            file: file.clone(),
                            playlist: pl,
                        });
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button("Add to list", |ui| {
                        ui.set_min_width(160.);
                        if lists.is_empty() {
                            ui.label(txt("Create a list above first", 12.5, colors.muted));
                        } else {
                            for (lid, lname) in &lists {
                                let member = memberships
                                    .get(lid)
                                    .is_some_and(|v| v.iter().any(|x| x == file));
                                let text = if member {
                                    format!("✓  {lname}")
                                } else {
                                    format!("    {lname}")
                                };
                                if ui.button(text).clicked() {
                                    toggle_membership =
                                        Some((*lid, lname.clone(), file.clone(), member));
                                    ui.close();
                                }
                            }
                        }
                    });
                    if let Some(lid) = self.selected_list
                        && ui.button("Remove from this list").clicked()
                    {
                        list_edit = Some((lid, file.clone(), 0));
                        ui.close();
                    }
                    if let Some(vid) = meta
                        .map(|m| m.video_id.clone())
                        .filter(|s| !s.is_empty())
                        .or_else(|| video_id_from_filename(file))
                        && ui.button("Download subtitles (EN/TR)").clicked()
                    {
                        fetch_subs_for = Some((file.clone(), vid, title.clone()));
                        ui.close();
                    }
                    if let Some(path) = file_paths.get(file)
                        && ui.button("Show in folder").clicked()
                    {
                        reveal_path = Some(path.clone());
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(txt("Delete from disk", 14., ACCENT)).clicked() {
                        delete_req = Some(file.clone());
                        ui.close();
                    }
                });

                if res.clicked() {
                    if self.select_mode {
                        if !self.selected_files.remove(file) {
                            self.selected_files.insert(file.clone());
                        }
                    } else {
                        let pl = self
                            .selected_list
                            .and_then(|lid| make_playlist(lid, global_idx));
                        action = Some(DownloadAction::Play {
                            file: file.clone(),
                            playlist: pl,
                        });
                    }
                }
            }
        }

        // Render floating drag ghost & handle drop release.
        if let Some((drag_file, drag_title)) = self.dragging.clone() {
            if let Some(pt) = pointer_pos {
                Area::new(Id::unique("offline-drag-ghost"))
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
                                } else if let Some((_, ref target_name)) = drop_target {
                                    format!("Add to {target_name}")
                                } else if self.selected_list.is_some() {
                                    "Drag over another video to reorder".into()
                                } else {
                                    "Drag onto a list above".into()
                                };
                                ui.label(txt(&drag_title, 13., colors.white));
                                ui.label(txt(&hint, 11.5, ACCENT));
                            });
                    });
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.dragging = None;
                if let Some(lid) = self.selected_list
                    && let Some(mut target_idx) = reorder_target
                {
                    if let Some(from) = visible_files.iter().position(|f| f == &drag_file)
                        && from < target_idx
                    {
                        target_idx = target_idx.saturating_sub(1);
                    }
                    if let Err(e) = db.reorder_offline_list_item(lid, &drag_file, target_idx) {
                        self.error = Some(e.to_string());
                    }
                } else if let Some((lid, lname)) = drop_target {
                    match db.add_to_offline_list(lid, &drag_file) {
                        Ok(true) => {
                            action = Some(DownloadAction::Notify(format!("Added to {lname}")));
                        }
                        Ok(false) => {
                            action = Some(DownloadAction::Notify(format!("Already in {lname}")));
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }

        if let Some(file) = delete_req {
            self.confirm_delete_files = vec![file];
        }

        // Centered on-screen confirmation modal for deleting downloaded video files
        // so the user never has to scroll back to the top of a long list to confirm.
        if !self.confirm_delete_files.is_empty() {
            let screen = ui.ctx().content_rect();
            let pending = self.confirm_delete_files.clone();
            let title_text = if pending.len() == 1 {
                "Delete downloaded video?"
            } else {
                "Delete downloaded videos?"
            };
            let prompt = if pending.len() == 1 {
                let f = &pending[0];
                let name = meta_map
                    .get(f)
                    .map(|m| m.title.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| display_title_from_filename(f));
                format!(
                    "“{name}” will be permanently removed from disk, along with its local thumbnail and subtitles."
                )
            } else {
                format!(
                    "{} downloaded videos will be permanently removed from disk, along with their local thumbnails and subtitles.",
                    pending.len()
                )
            };
            let mut cancel = ui.input(|i| i.key_pressed(Key::Escape));
            let mut confirm = false;
            Area::new(Id::unique("offline-delete-scrim"))
                .fixed_pos(screen.min)
                .order(Order::Foreground)
                .show(ui.ctx(), |ui| {
                    let (rect, res) = ui.allocate_exact_size(screen.size(), Sense::click());
                    ui.painter()
                        .rect_filled(rect, 0, Color32::from_black_alpha(150));
                    if res.clicked() {
                        cancel = true;
                    }
                });
            Area::new(Id::unique("offline-delete-dialog"))
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .order(Order::Tooltip)
                .show(ui.ctx(), |ui| {
                    Frame::NONE
                        .fill(colors.raised)
                        .stroke(Stroke::new(1., colors.line))
                        .corner_radius(14)
                        .inner_margin(Margin::same(20))
                        .shadow(ui.style().visuals.popup_shadow)
                        .show(ui, |ui| {
                            ui.set_width((screen.width() - 48.).clamp(260., 400.));
                            ui.label(
                                RichText::new(title_text)
                                    .font(bold(16.))
                                    .color(colors.white),
                            );
                            ui.add_space(8.);
                            ui.label(txt(&prompt, 13.5, colors.body));
                            ui.add_space(16.);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.;
                                if ui
                                    .add(
                                        Button::new(txt("Delete permanently", 14., Color32::WHITE))
                                            .fill(ACCENT)
                                            .corner_radius(8),
                                    )
                                    .clicked()
                                {
                                    confirm = true;
                                }
                                if ui.add(Button::new("Cancel").corner_radius(8)).clicked() {
                                    cancel = true;
                                }
                            });
                        });
                });
            if confirm {
                self.confirm_delete_files.clear();
                let (deleted, err) = self.delete_files(db, &pending);
                if let Some(e) = err {
                    self.error = Some(e);
                }
                if deleted > 0 {
                    action = Some(DownloadAction::Notify(if deleted == 1 {
                        "Deleted video from disk".into()
                    } else {
                        format!("Deleted {deleted} videos from disk")
                    }));
                }
            } else if cancel {
                self.confirm_delete_files.clear();
            }
        }

        if let Some((lid, lname, file, was_member)) = toggle_membership {
            let res = if was_member {
                db.remove_from_offline_list(lid, &file).map(|()| false)
            } else {
                db.add_to_offline_list(lid, &file)
            };
            match res {
                Ok(added) => {
                    action = Some(DownloadAction::Notify(if added {
                        format!("Added to {lname}")
                    } else if was_member {
                        format!("Removed from {lname}")
                    } else {
                        format!("Already in {lname}")
                    }));
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Some((lid, file, dir)) = list_edit {
            if let Err(e) = db.move_offline_list_item(lid, &file, dir) {
                self.error = Some(e.to_string());
            } else if dir == 0 {
                action = Some(DownloadAction::Notify("Removed from list".into()));
            }
        }
        if let Some((file, vid, title)) = fetch_subs_for {
            let existing = meta_map.get(&file);
            let item = Item {
                id: vid,
                title,
                channel: existing.map(|m| m.channel.clone()).unwrap_or_default(),
                duration: existing.map(|m| m.duration.clone()).unwrap_or_default(),
                ..Default::default()
            };
            self.spawn_assets_fetch(ui.ctx(), item, file, true);
            action = Some(DownloadAction::Notify("Fetching EN/TR subtitles…".into()));
        }
        if let Some(path) = reveal_path {
            self.reveal(&path);
        }

        action
    }
}

pub fn local(name: &str) -> anyhow::Result<crate::api::Streams> {
    local_in(&folder()?, name)
}

fn local_in(dir: &Path, name: &str) -> anyhow::Result<crate::api::Streams> {
    let path = scan(dir)?
        .into_iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(name))
        .ok_or_else(|| anyhow::anyhow!("This MP4 is no longer in Ember / Downloads."))?;
    Ok(crate::api::Streams {
        video: path.to_string_lossy().into_owned(),
        audio: None,
        quality: "local".into(),
        height: 0,
        choices: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires a downloaded test MP4 and audio device"]
    fn offline_playback() -> anyhow::Result<()> {
        let Some(test_dir) = std::env::var_os("EMBER_TEST_DOWNLOADS") else {
            return Ok(());
        };
        let dir = PathBuf::from(test_dir);
        let files = scan(&dir)?;
        let name = files[0].file_name().unwrap().to_str().unwrap();
        assert!(local_in(&dir, "../other.mp4").is_err());
        for at in [0., 300.] {
            let p = crate::player::Player::start(
                &Context::default(),
                local_in(&dir, name)?,
                at,
                0.,
                false,
                0.,
            );
            let start = std::time::Instant::now();
            let mut frames = 0;
            loop {
                let (pos, len, im, error, done) = p.poll(false, 0.);
                if let Some(e) = error {
                    anyhow::bail!("{e}");
                }
                frames += usize::from(im.is_some());
                if frames >= 5 && pos > at + 0.4 && len > 300. {
                    println!("Offline playback at {pos} with {frames} frames");
                    break;
                }
                anyhow::ensure!(
                    !done && start.elapsed().as_secs() < 10,
                    "Offline playback stalled at {pos}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }

    #[test]
    fn downloads_folder_lives_inside_ember_folder() -> anyhow::Result<()> {
        let dir = folder()?;
        assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("Downloads"));
        Ok(())
    }

    #[test]
    fn cleans_ytdlp_stderr_error_lines() {
        assert_eq!(
            clean_ytdlp_error("ERROR: [youtube] -sGBeJfB8MU: HTTP Error 403: Forbidden").as_deref(),
            Some("HTTP Error 403: Forbidden")
        );
        assert_eq!(
            clean_ytdlp_error("ERROR: Requested format is not available.").as_deref(),
            Some("Requested format is not available.")
        );
        assert_eq!(clean_ytdlp_error("WARNING: something"), None);
    }

    #[test]
    fn detects_saved_videos_and_metadata() {
        let files = vec![PathBuf::from("Example [aqz-KE-bpKQ].mp4")];
        assert!(saved(&files, "aqz-KE-bpKQ"));
        assert_eq!(
            video_id_from_filename("Example [aqz-KE-bpKQ].mp4").as_deref(),
            Some("aqz-KE-bpKQ")
        );
        assert_eq!(
            display_title_from_filename("Example [aqz-KE-bpKQ].mp4"),
            "Example"
        );
        assert_eq!(video_id_from_filename("plain.mp4"), None);
    }

    #[test]
    fn reads_non_utf8_ytdlp_output_without_stopping() {
        // Simulate Turkish cp1254 bytes (Ü=0xDC, ş=0xFE, ı=0xFD) followed by progress.
        let mut raw = Vec::new();
        raw.extend_from_slice(b"[download] Destination: ");
        raw.extend_from_slice(&[0xDC, b'n', b'i', b'v', b' ', b'H', b'o', 0xFE, b'\r', b'\n']);
        raw.extend_from_slice(b"  50.0%\n");
        raw.extend_from_slice(b" 100.0%\n");
        let mut seen = Vec::new();
        read_lossy_lines(raw.as_slice(), |line| {
            seen.push(line.to_owned());
            true
        });
        assert_eq!(seen.len(), 3);
        assert!(seen[0].starts_with("[download] Destination:"));
        assert_eq!(seen[1], "  50.0%");
        assert_eq!(seen[2], " 100.0%");
    }

    #[test]
    fn cancels_queued_playlist_jobs_cleanly() {
        let mut d = Downloads::default();
        for (idx, list) in [(0, Some(7)), (1, Some(7)), (2, None), (3, Some(9))] {
            d.queue.push_back(Job {
                item: Item {
                    id: format!("video00000{idx}"),
                    title: format!("Video {idx}"),
                    ..Default::default()
                },
                cap: 720,
                audio_lang: "original".into(),
                attempt: 0,
                reason: String::new(),
                auto_list: list,
            });
        }
        assert_eq!(d.cancel_playlist(7), 2);
        assert_eq!(d.queue.len(), 2);
        assert!(d.queue.iter().all(|j| j.auto_list != Some(7)));
        assert_eq!(d.cancel_all(), 2);
        assert!(d.queue.is_empty());
    }

    #[test]
    fn pauses_resumes_and_persists_download_queue() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ember-queue-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let path = dir.join("queue.json");
        let mut d = Downloads::default();
        d.queue.push_back(Job {
            item: Item {
                id: "aaaaaaaaaaa".into(),
                title: "Lesson 1".into(),
                ..Default::default()
            },
            cap: 480,
            audio_lang: "original".into(),
            attempt: 0,
            reason: String::new(),
            auto_list: Some(5),
        });
        d.pause();
        assert!(d.paused);
        let jobs: Vec<Job> = d.queue.iter().cloned().collect();
        save_queue_to(&path, d.paused, &jobs);
        let loaded = load_queue_from(&path).expect("saved queue");
        assert!(loaded.paused);
        assert_eq!(loaded.jobs.len(), 1);
        assert_eq!(loaded.jobs[0].item.id, "aaaaaaaaaaa");
        assert_eq!(loaded.jobs[0].auto_list, Some(5));
        d.resume();
        assert!(!d.paused);
        save_queue_to(&path, false, &[]);
        assert!(!path.exists());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn resolves_local_thumbnail_key() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ember-thumb-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let meta = dir.join(".meta");
        fs::create_dir_all(&meta)?;
        let img = meta.join("aqz-KE-bpKQ.jpg");
        fs::write(&img, b"fakejpg")?;
        let key = local_thumb_key(&dir, "Big Buck Bunny [aqz-KE-bpKQ].mp4", None);
        assert_eq!(key, format!("local://{}", img.display()));
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

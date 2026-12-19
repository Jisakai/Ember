use crate::{
    model::Item,
    style::{Palette, card},
};
use eframe::egui::*;
use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::Duration,
};

#[derive(Clone)]
struct Job {
    item: Item,
    cap: u32,
    audio_lang: String,
}
struct Active {
    job: Job,
    child: Child,
    events: Receiver<String>,
    status: String,
    cancelled: bool,
}
impl Drop for Active {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}
#[derive(Default)]
pub struct Downloads {
    queue: VecDeque<Job>,
    active: Option<Active>,
    failed: Vec<Job>,
    files: Vec<PathBuf>,
    loaded: bool,
    error: Option<String>,
}
fn folder() -> anyhow::Result<PathBuf> {
    let dirs = directories::UserDirs::new()
        .ok_or_else(|| anyhow::anyhow!("Windows profile unavailable"))?;
    Ok(dirs
        .download_dir()
        .map(Path::to_owned)
        .unwrap_or_else(|| dirs.home_dir().join("Downloads"))
        .join("Ember"))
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
fn saved(files: &[PathBuf], id: &str) -> bool {
    let suffix = format!("[{id}]");
    files.iter().any(|p| {
        p.file_stem()
            .is_some_and(|s| s.to_string_lossy().ends_with(&suffix))
    })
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
    let cap = job.cap;
    let audio = crate::api::ytdlp_audio_selector(&job.audio_lang, true);
    let format = format!(
        "bv[height<={cap}][ext=mp4][vcodec^=avc1]+({audio})/bv[height<={cap}][ext=mp4]+({audio})/b[height<={cap}][ext=mp4]"
    );
    let mut child = Command::new(bin.join("resolver/yt-dlp.exe"))
        .current_dir(bin)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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
            "--extractor-args",
            "youtube:skip=hls,dash",
            "--socket-timeout",
            "12",
            "--retries",
            "2",
            "--match-filter",
            "!is_live & !was_live",
            "--windows-filenames",
            "--merge-output-format",
            "mp4",
            "-P",
        ])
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
    let (tx, events) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let mut track = "Video";
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let s = line.trim();
            if s.starts_with("[download] Destination:") {
                track = if s.ends_with(".m4a") {
                    "Audio"
                } else {
                    "Video"
                };
            }
            let msg = if let Some(p) = s.strip_suffix('%').and_then(|p| p.parse::<f32>().ok()) {
                format!("{track}  {p:.1}%")
            } else if s.starts_with("[Merger]") {
                "Combining audio and video…".into()
            } else {
                continue;
            };
            if tx.send(msg).is_err() {
                break;
            }
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        ctx.request_repaint();
    });
    Ok(Active {
        job: job.clone(),
        child,
        events,
        status: "Preparing…".into(),
        cancelled: false,
    })
}
impl Downloads {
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
        });
        "Added to Downloads"
    }
    pub fn tick(&mut self, ctx: &Context) -> Option<&'static str> {
        if let Some(a) = &mut self.active {
            ctx.request_repaint_after(Duration::from_millis(350));
            if let Some(s) = a.events.try_iter().last() {
                a.status = s;
            }
            let ok = match a.child.try_wait() {
                Ok(None) => return None,
                Ok(Some(s)) => s.success(),
                Err(_) => false,
            };
            let a = self.active.take().unwrap();
            self.refresh();
            if a.cancelled {
                return Some("Download cancelled");
            }
            if ok && saved(&self.files, &a.job.item.id) {
                return Some("Saved to Downloads");
            }
            self.failed.push(a.job.clone());
            return Some("Download failed · Open Downloads to retry");
        }
        let j = self.queue.pop_front()?;
        ctx.request_repaint();
        let start = || -> anyhow::Result<Active> {
            let dir = folder()?;
            let exe = std::env::current_exe()?;
            launch(&j, &dir, exe.parent().unwrap(), ctx)
        };
        match start() {
            Ok(a) => {
                self.active = Some(a);
                None
            }
            Err(e) => {
                self.error = Some(e.to_string());
                self.failed.push(j);
                Some("Could not start download")
            }
        }
    }
    fn open(&mut self, path: &Path) {
        let result = Command::new("explorer.exe").arg(path).spawn();
        if let Err(e) = result {
            self.error = Some(e.to_string());
        }
    }
    pub fn show(&mut self, ui: &mut Ui) -> Option<String> {
        if !self.loaded {
            self.refresh();
        }
        let colors = Palette::for_ui(ui);
        ui.add_space(10.);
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
            ui.colored_label(colors.muted, "MP4  ·  Downloads / Ember");
        });
        ui.add_space(10.);
        if let Some(e) = &self.error {
            ui.label(e);
        }
        if let Some(a) = &mut self.active {
            card(ui).show(ui, |ui| {
                ui.strong(&a.job.item.title);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&a.status);
                    if ui
                        .add_enabled(
                            !a.cancelled && !a.status.starts_with("Combining"),
                            Button::new("Cancel"),
                        )
                        .clicked()
                    {
                        a.cancelled = a.child.kill().is_ok();
                    }
                });
            });
        }
        self.queue.retain(|j| {
            ui.horizontal(|ui| {
                let keep = !ui.button("Cancel").clicked();
                ui.label(format!("Queued · up to {}p", j.cap));
                ui.add(Label::new(&j.item.title).truncate());
                keep
            })
            .inner
        });
        self.failed.retain(|j| {
            ui.horizontal(|ui| {
                if ui.button("Retry").clicked() {
                    self.queue.push_back(j.clone());
                    ui.ctx().request_repaint();
                    return false;
                }
                let keep = !ui.button("Dismiss").clicked();
                ui.label("Failed");
                ui.add(Label::new(&j.item.title).truncate());
                keep
            })
            .inner
        });
        if self.files.is_empty()
            && self.queue.is_empty()
            && self.active.is_none()
            && self.failed.is_empty()
        {
            ui.add_space(24.);
            ui.label("Select Download under a video or right-click a video card to save it here.");
        }
        let mut open = None;
        for path in &self.files {
            let title = path.file_stem().unwrap().to_string_lossy();
            ui.add_space(6.);
            card(ui).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button("Play")
                        .on_hover_text("Play offline in Ember")
                        .clicked()
                    {
                        open = Some(path.clone());
                    }
                    ui.add(Label::new(title.as_ref()).truncate())
                        .on_hover_text(title.as_ref());
                });
            });
        }
        open.and_then(|path| path.file_name()?.to_str().map(str::to_owned))
    }
}
pub fn local(name: &str) -> anyhow::Result<crate::api::Streams> {
    local_in(&folder()?, name)
}
fn local_in(dir: &Path, name: &str) -> anyhow::Result<crate::api::Streams> {
    let path = scan(dir)?
        .into_iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(name))
        .ok_or_else(|| anyhow::anyhow!("This MP4 is no longer in Downloads / Ember."))?;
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
    fn detects_saved_videos() {
        let files = vec![PathBuf::from("Example [aqz-KE-bpKQ].mp4")];
        assert!(saved(&files, "aqz-KE-bpKQ"));
        assert!(!saved(&files, "another"));
    }
}

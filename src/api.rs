use crate::model::*;
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use serde_json::{Value as V, json};
use std::{
    collections::HashSet,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(18)))
        .build()
        .into()
});
static WORKING: Mutex<&str> = Mutex::new("IOS");
pub const CLIENTS: [&str; 4] = ["Auto", "IOS", "ANDROID", "WEB"];
pub const AUDIO_LANGS: [(&str, &str); 13] = [
    ("original", "Original (default)"),
    ("en", "English"),
    ("tr", "Turkish"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
    ("it", "Italian"),
];
pub const YT_LANGS: [(&str, &str, &str); 7] = [
    ("en", "US", "English (US)"),
    ("tr", "TR", "Türkçe (TR)"),
    ("de", "DE", "Deutsch (DE)"),
    ("es", "ES", "Español (ES)"),
    ("fr", "FR", "Français (FR)"),
    ("ja", "JP", "日本語 (JP)"),
    ("ko", "KR", "한국어 (KR)"),
];
static YT_LANG_IDX: AtomicUsize = AtomicUsize::new(0);
pub const COOKIE_BROWSERS: &[(&str, &str)] = &[
    ("off", "Off (anonymous)"),
    ("firefox", "Firefox"),
    ("edge", "Microsoft Edge"),
    ("chrome", "Google Chrome"),
    ("brave", "Brave"),
    ("opera", "Opera"),
];
static COOKIE_BROWSER_IDX: AtomicUsize = AtomicUsize::new(0);
pub fn set_cookies_browser(code: &str) {
    let idx = COOKIE_BROWSERS
        .iter()
        .position(|(c, _)| c.eq_ignore_ascii_case(code))
        .unwrap_or(0);
    COOKIE_BROWSER_IDX.store(idx, Relaxed);
}
pub fn cookies_browser() -> Option<&'static str> {
    let idx = COOKIE_BROWSER_IDX.load(Relaxed);
    COOKIE_BROWSERS
        .get(idx)
        .map(|(c, _)| *c)
        .filter(|c| *c != "off")
}
pub fn cookies_browser_label(code: &str) -> &'static str {
    COOKIE_BROWSERS
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map(|(_, label)| *label)
        .unwrap_or(COOKIE_BROWSERS[0].1)
}
pub fn set_yt_lang(code: &str) {
    let idx = YT_LANGS
        .iter()
        .position(|(hl, _, _)| *hl == code)
        .unwrap_or(0);
    YT_LANG_IDX.store(idx, Relaxed);
}
pub fn yt_lang_label(code: &str) -> &'static str {
    YT_LANGS
        .iter()
        .find(|(hl, _, _)| *hl == code)
        .map(|(_, _, label)| *label)
        .unwrap_or("English (US)")
}
pub fn audio_lang_label(code: &str) -> &'static str {
    AUDIO_LANGS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, label)| *label)
        .unwrap_or("Original (default)")
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Rendition {
    pub height: u32,
    pub(crate) video: String,
    pub(crate) audio: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Streams {
    pub video: String,
    pub audio: Option<String>,
    pub quality: String,
    pub height: u32,
    pub choices: std::sync::Arc<Vec<Rendition>>,
}
impl Streams {
    pub fn select(&mut self, cap: u32) -> bool {
        let Some(choice) = self
            .choices
            .iter()
            .filter(|r| r.height <= cap)
            .max_by_key(|r| r.height)
        else {
            return false;
        };
        if self.height == choice.height {
            return false;
        }
        self.height = choice.height;
        self.video = choice.video.clone();
        self.audio = choice.audio.clone();
        true
    }
}
#[derive(Default, Debug)]
pub struct Data {
    pub avatar: String,
    pub storyboard: Option<Storyboard>,
    pub subtitles: Vec<crate::subtitles::Track>,
    pub title: String,
    pub items: Vec<Item>,
    pub video: Option<Item>,
    pub description: String,
    pub duration: f64,
    pub streams: Option<Streams>,
    pub error: String,
    pub comments: Vec<(String, String)>,
    pub more: String,
    pub channel_id: String,
    pub sort_chips: Vec<(String, String)>,
    pub playlists_params: String,
}
#[derive(Debug)]
pub struct Storyboard {
    template: String,
    count: usize,
    columns: usize,
    rows: usize,
    interval: f64,
}
impl Storyboard {
    fn parse(spec: &str, duration: f64) -> Option<Self> {
        let mut parts = spec.split('|');
        let base = parts.next()?;
        if !is_sheet(base) {
            return None;
        }
        parts
            .enumerate()
            .filter_map(|(level, description)| {
                let fields: Vec<_> = description.split('#').collect();
                if fields.len() != 8 {
                    return None;
                }
                let number = |n: usize| fields[n].parse::<usize>().ok();
                let (w, h, count, columns, rows, ms) = (
                    number(0)?,
                    number(1)?,
                    number(2)?,
                    number(3)?,
                    number(4)?,
                    number(5)?,
                );
                if count == 0
                    || w == 0
                    || h == 0
                    || columns == 0
                    || rows == 0
                    || w.checked_mul(columns)? > 1024
                    || h.checked_mul(rows)? > 1024
                {
                    return None;
                }
                let interval = if ms > 0 {
                    ms as f64 / 1000.
                } else {
                    duration / count as f64
                };
                if interval <= 0. {
                    return None;
                }
                let mut template = base
                    .replace("$L", &level.to_string())
                    .replace("$N", fields[6]);
                if !fields[7].is_empty() {
                    template.push(if template.contains('?') { '&' } else { '?' });
                    template.push_str("sigh=");
                    template.push_str(fields[7]);
                }
                Some((
                    w.min(180),
                    Self {
                        template,
                        count,
                        columns,
                        rows,
                        interval,
                    },
                ))
            })
            .max_by_key(|(w, _)| *w)
            .map(|(_, board)| board)
    }
    pub fn tile(&self, seconds: f64) -> (String, eframe::egui::Rect) {
        use eframe::egui::{Rect, pos2, vec2};
        let n = ((seconds / self.interval) as usize).min(self.count - 1);
        let per = self.columns * self.rows;
        let url = self.template.replace("$M", &(n / per).to_string());
        let dx = 1. / self.columns as f32;
        let dy = 1. / self.rows as f32;
        (
            url,
            Rect::from_min_size(
                pos2(
                    (n % self.columns) as f32 * dx,
                    (n % per / self.columns) as f32 * dy,
                ),
                vec2(dx, dy),
            ),
        )
    }
}
pub fn is_sheet(url: &str) -> bool {
    url.starts_with("https://i.ytimg.com/sb/")
}
fn post(method: &str, mut body: V, client: &str) -> Result<V> {
    let version = match client {
        "IOS" => "21.03.2",
        "ANDROID" => "21.03.35",
        _ => "2.20260114.01.00",
    };
    let (hl, gl, _) = YT_LANGS
        .get(YT_LANG_IDX.load(Relaxed))
        .copied()
        .unwrap_or(YT_LANGS[0]);
    body["context"] =
        json!({"client":{"clientName":client,"clientVersion":version,"hl":hl,"gl":gl}});
    let mut r = HTTP
        .post(format!(
            "https://www.youtube.com/youtubei/v1/{method}?prettyPrint=false"
        ))
        .send_json(body)?;
    let text = r
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()?;
    crate::usage::add_browse(text.len() as u64);
    Ok(serde_json::from_str(&text)?)
}
pub fn thumbnail(url: &str) -> Result<eframe::egui::ColorImage> {
    if let Some(local) = url.strip_prefix("local://") {
        return local_thumbnail(std::path::Path::new(local));
    }
    let url = if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url.to_owned()
    };
    ensure!(url.starts_with("https://"));
    let bytes = HTTP
        .get(url.as_str())
        .call()?
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()?;
    crate::usage::add_browse(bytes.len() as u64);
    decode_thumbnail_bytes(&bytes, is_sheet(&url))
}
fn decode_thumbnail_bytes(bytes: &[u8], sheet: bool) -> Result<eframe::egui::ColorImage> {
    // A small compressed file can expand to a very large allocation.
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let im = reader.decode()?;
    let im = if sheet {
        ensure!(im.width() <= 1024 && im.height() <= 1024);
        im.to_rgba8()
    } else {
        im.thumbnail(im.width().min(320), 240).to_rgba8()
    };
    Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
        [im.width() as _, im.height() as _],
        &im,
    ))
}
pub fn local_thumbnail(path: &std::path::Path) -> Result<eframe::egui::ColorImage> {
    let meta = std::fs::metadata(path)?;
    ensure!(meta.len() <= 2 * 1024 * 1024, "Thumbnail file is too large");
    let bytes = std::fs::read(path)?;
    decode_thumbnail_bytes(&bytes, false)
}
pub fn download_thumbnail_file(url: &str, dest: &std::path::Path) -> Result<()> {
    let url = if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url.to_owned()
    };
    ensure!(url.starts_with("https://"));
    let bytes = HTTP
        .get(url.as_str())
        .call()?
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()?;
    crate::usage::add_download(bytes.len() as u64);
    // Validate the image decodes safely before writing it to disk.
    let _ = decode_thumbnail_bytes(&bytes, false)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, dest)?;
    Ok(())
}
pub fn caption_tracks(id: &str) -> Vec<crate::subtitles::Track> {
    for client in ["IOS", "WEB"] {
        if let Ok(r) = post("player", json!({"videoId": id}), client) {
            let tracks = crate::subtitles::extract_tracks(&r);
            if !tracks.is_empty() {
                return tracks;
            }
        }
    }
    Vec::new()
}
fn s(v: &V) -> String {
    v.as_str().unwrap_or_default().into()
}
fn label(v: &V) -> String {
    if let Some(t) = v["simpleText"]
        .as_str()
        .or(v["content"].as_str())
        .or(v.as_str())
    {
        return t.into();
    }
    arr(&v["runs"]).iter().map(|x| s(&x["text"])).collect()
}
fn arr(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn find<'a>(v: &'a V, k: &str) -> Option<&'a V> {
    match v {
        V::Object(m) => m.get(k).or_else(|| m.values().find_map(|x| find(x, k))),
        V::Array(a) => a.iter().find_map(|x| find(x, k)),
        _ => None,
    }
}
fn get<'a>(v: &'a V, k: &str) -> &'a V {
    find(v, k).unwrap_or(&V::Null)
}
fn excluded(v: &V) -> bool {
    match v {
        V::Object(m) => m.iter().any(|(k, x)| match k.as_str() {
            "reelWatchEndpoint" | "liveBroadcastDetails" | "shortsLockupViewModel" => true,
            "isLive" | "isLiveContent" | "isUpcoming" => x == true,
            "url" | "canonicalBaseUrl" => x
                .as_str()
                .is_some_and(|t| t.contains("/shorts/") || t.starts_with("/live/")),
            "style" | "badgeStyle" | "label" | "text" | "iconType" | "iconName" => matches!(
                x.as_str(),
                Some(
                    "LIVE"
                        | "LIVE NOW"
                        | "BADGE_STYLE_TYPE_LIVE_NOW"
                        | "THUMBNAIL_OVERLAY_BADGE_STYLE_LIVE"
                        | "SHORTS"
                        | "YOUTUBE_SHORTS_FILL"
                        | "BADGE_STYLE_TYPE_MEMBERS_ONLY"
                        | "BADGE_STYLE_TYPE_YPC"
                        | "SPONSORSHIP_STAR"
                        | "Members only"
                        | "Members first"
                        | "Üyelere özel"
                )
            ),
            _ => excluded(x),
        }),
        V::Array(a) => a.iter().any(excluded),
        _ => false,
    }
}
fn thumb(v: &V) -> String {
    let a = arr(v);
    s(&a.iter()
        .find(|x| x["width"].as_u64().unwrap_or(0) >= 300)
        .or(a.last())
        .unwrap_or(&V::Null)["url"])
}
fn item(v: &V, kind: &str) -> Option<Item> {
    let is_pl_kind = matches!(kind, "gridPlaylistRenderer" | "playlistRenderer");
    if !is_pl_kind && kind != "lockupViewModel" && excluded(v) {
        return None;
    }
    let mut i = Item::default();
    if kind == "lockupViewModel" {
        let ct = s(&v["contentType"]);
        if ct == "LOCKUP_CONTENT_TYPE_PLAYLIST" || ct == "LOCKUP_CONTENT_TYPE_COURSE" {
            i.is_playlist = true;
            i.id = s(&v["contentId"]);
            let meta = &v["metadata"]["lockupMetadataViewModel"];
            i.title = label(&meta["title"]);
            i.thumb = thumb(get(&v["contentImage"], "sources"));
            i.duration = label(&get(v, "thumbnailBadgeViewModel")["text"]);
            i.info = if ct == "LOCKUP_CONTENT_TYPE_COURSE" {
                "Course".into()
            } else {
                "Playlist".into()
            };
        } else {
            if ct != "LOCKUP_CONTENT_TYPE_VIDEO" || excluded(v) {
                return None;
            }
            i.id = s(&v["contentId"]);
            let meta = &v["metadata"]["lockupMetadataViewModel"];
            i.title = label(&meta["title"]);
            let rows = &meta["metadata"]["contentMetadataViewModel"]["metadataRows"];
            let row = |n: usize| {
                arr(&rows[n]["metadataParts"])
                    .iter()
                    .map(|p| label(&p["text"]))
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            if arr(rows).len() > 1 {
                i.channel = row(0);
                i.info = row(1)
            } else {
                i.info = row(0)
            }
            i.owner = s(get(meta, "browseId"));
            i.thumb = thumb(get(&v["contentImage"], "sources"));
            i.duration = label(&get(v, "thumbnailBadgeViewModel")["text"]);
        }
    } else if is_pl_kind {
        i.is_playlist = true;
        i.id = s(&v["playlistId"]);
        i.title = label(&v["title"]);
        i.thumb = thumb(&v["thumbnail"]["thumbnails"]);
        if i.thumb.is_empty() {
            i.thumb = thumb(&v["thumbnails"][0]["thumbnails"]);
        }
        let cnt = label(&v["videoCountShortText"]);
        i.duration = if !cnt.is_empty() {
            format!("{cnt} videos")
        } else {
            let full = label(&v["videoCountText"]);
            if !full.is_empty() {
                full
            } else {
                let n = label(&v["videoCount"]);
                if !n.is_empty() {
                    format!("{n} videos")
                } else {
                    String::new()
                }
            }
        };
        i.info = "Playlist".into();
    } else {
        i.is_channel = kind == "channelRenderer";
        i.id = s(&v[if i.is_channel { "channelId" } else { "videoId" }]);
        i.title = label(&v["title"]);
        i.thumb = thumb(&v["thumbnail"]["thumbnails"]);
        let by = if v["ownerText"].is_null() {
            &v["shortBylineText"]
        } else {
            &v["ownerText"]
        };
        i.channel = label(by);
        i.owner = s(get(by, "browseId"));
        i.duration = label(&v["lengthText"]);
        i.info = if i.is_channel {
            label(&v["subscriberCountText"])
        } else {
            [
                label(&v["shortViewCountText"]),
                label(&v["publishedTimeText"]),
            ]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        };
    }
    (!i.id.is_empty() && !i.title.is_empty()).then_some(i)
}
fn collect(v: &V, out: &mut Data, seen: &mut HashSet<String>) {
    match v {
        V::Object(m) => {
            for (k, x) in m {
                match k.as_str() {
                    "videoRenderer"
                    | "gridVideoRenderer"
                    | "compactVideoRenderer"
                    | "playlistVideoRenderer"
                    | "gridPlaylistRenderer"
                    | "playlistRenderer"
                    | "channelRenderer"
                    | "lockupViewModel" => {
                        if let Some(i) = item(x, k)
                            && seen.insert(i.id.clone())
                        {
                            out.items.push(i)
                        }
                    }
                    "continuationItemRenderer" | "continuationItemViewModel" => {
                        let tok = s(get(x, "token"));
                        if out.more.is_empty() && !tok.is_empty() {
                            out.more = tok;
                        }
                    }
                    "reelShelfRenderer" => collect(&x["items"], out, seen),
                    "shortsLockupViewModel" | "reelItemRenderer" => {
                        let id = s(get(x, "videoId"));
                        let title = label(&x["overlayMetadata"]["primaryText"]);
                        let title = if title.is_empty() {
                            label(&x["headline"])
                        } else {
                            title
                        };
                        if id.len() == 11 && !title.is_empty() && seen.insert(id.clone()) {
                            out.items.push(Item {
                                thumb: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
                                id,
                                title,
                                short: true,
                                duration: "Short".into(),
                                ..Default::default()
                            });
                        }
                    }
                    "adSlotRenderer"
                    | "promotedSparklesWebRenderer"
                    | "shelfRenderer"
                    | "richShelfRenderer"
                    | "promotedVideoRenderer" => (),
                    _ => collect(x, out, seen),
                }
            }
        }
        V::Array(a) => {
            for x in a {
                collect(x, out, seen)
            }
        }
        _ => (),
    }
}
fn params(f: Filters) -> String {
    let mut bytes = vec![];
    if f.sort > 0 {
        bytes.extend([8, [0, 2, 3, 1][f.sort]])
    }
    let mut filter = vec![];
    for (k, val) in [(8, f.date), (16, f.kind), (24, [0, 1, 3, 2][f.length])] {
        if val > 0 {
            filter.extend([k, val as u8])
        }
    }
    if !filter.is_empty() {
        bytes.extend([18, filter.len() as u8]);
        bytes.extend(filter)
    }
    base64::engine::general_purpose::STANDARD
        .encode(bytes)
        .replace('=', "%3D")
}
pub const CHANNEL_VIDEOS_PARAMS: &str = "EgZ2aWRlb3PyBgQKAjoA";
pub const CHANNEL_PLAYLISTS_PARAMS: &str = "EglwbGF5bGlzdHPyBgoKCEIGCgIQaCIA";

fn extract_channel_meta(r: &V, d: &mut Data) {
    for tab in arr(&r["contents"]["twoColumnBrowseResultsRenderer"]["tabs"]) {
        let tr = &tab["tabRenderer"];
        if tr.is_null() {
            continue;
        }
        let ep = &tr["endpoint"]["browseEndpoint"];
        let base_url = s(&ep["canonicalBaseUrl"]);
        let title = s(&tr["title"]);
        let p = s(&ep["params"]);
        if !p.is_empty()
            && (base_url.ends_with("/playlists") || title.eq_ignore_ascii_case("playlists"))
        {
            d.playlists_params = p;
        }
        if tr["selected"] == true {
            let header = &tr["content"]["richGridRenderer"]["header"];
            for c in arr(&header["chipBarViewModel"]["chips"]) {
                let cv = &c["chipViewModel"];
                let text = s(&cv["text"]);
                let tok = s(&cv["tapCommand"]["innertubeCommand"]["continuationCommand"]["token"]);
                if !text.is_empty() && !tok.is_empty() {
                    d.sort_chips.push((text, tok));
                }
            }
            if d.sort_chips.is_empty() {
                for c in arr(&header["feedFilterChipBarRenderer"]["contents"]) {
                    let cr = &c["chipCloudChipRenderer"];
                    let text = label(&cr["text"]);
                    let tok = s(&cr["navigationEndpoint"]["continuationCommand"]["token"]);
                    if !text.is_empty() && !tok.is_empty() {
                        d.sort_chips.push((text, tok));
                    }
                }
            }
        }
    }
}

pub fn channel_feed(
    id: &str,
    url: &str,
    tab_params: &str,
    query: &str,
    token: &str,
) -> Result<Data> {
    let mut d = Data::default();
    let resolved_id = if token.is_empty() && (id.starts_with('@') || id.contains('/')) {
        let r = post("navigation/resolve_url", json!({"url": url}), "WEB")?;
        s(&r["endpoint"]["browseEndpoint"]["browseId"])
    } else {
        id.to_owned()
    };
    ensure!(!resolved_id.is_empty(), "Channel not found");
    d.channel_id = resolved_id.clone();
    let body = if !token.is_empty() {
        json!({"continuation": token})
    } else if !query.is_empty() {
        json!({"browseId": resolved_id, "params": "EgZzZWFyY2jyBgQKAloA", "query": query})
    } else {
        let p = if tab_params.is_empty() {
            CHANNEL_VIDEOS_PARAMS
        } else {
            tab_params
        };
        json!({"browseId": resolved_id, "params": p})
    };
    let r = post("browse", body, "WEB")?;
    let channel = get(&r["metadata"], "channelMetadataRenderer");
    d.avatar = thumb(&channel["avatar"]["thumbnails"]);
    d.title = label(&channel["title"]);
    if d.title.is_empty() {
        d.title = label(
            get(&r["header"], "dynamicTextViewModel")
                .get("text")
                .unwrap_or(&V::Null),
        )
    }
    extract_channel_meta(&r, &mut d);
    collect(&r, &mut d, &mut HashSet::new());
    if d.items.is_empty()
        && let Some(alert) = find(&r, "alertRenderer")
    {
        bail!("{}", label(&alert["text"]))
    }
    Ok(d)
}

pub fn playlist_all_items(id: &str, max_items: usize) -> Result<(String, Vec<Item>)> {
    let page = Page::Remote(id.to_owned());
    let first = feed(&page, "")?;
    let title = first.title.clone();
    let mut items: Vec<Item> = first
        .items
        .into_iter()
        .filter(|i| !i.is_channel && !i.is_playlist)
        .take(max_items)
        .collect();
    let mut seen: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
    let mut token = first.more;
    let mut rounds = 0;
    while !token.is_empty() && items.len() < max_items && rounds < 15 {
        rounds += 1;
        let Ok(next) = feed(&page, &token) else {
            break;
        };
        let mut added = 0;
        for it in next.items {
            if !it.is_channel && !it.is_playlist && seen.insert(it.id.clone()) {
                items.push(it);
                added += 1;
                if items.len() >= max_items {
                    break;
                }
            }
        }
        if added == 0 {
            break;
        }
        token = next.more;
    }
    Ok((title, items))
}

pub fn feed(page: &Page, token: &str) -> Result<Data> {
    if let Page::Channel(id, q) = page {
        return channel_feed(id, &page.url(), CHANNEL_VIDEOS_PARAMS, q, token);
    }
    let mut d = Data::default();
    let (method, body) = match page {
        Page::Search(q, f) => ("search", json!({"query":q,"params":params(*f)})),
        Page::Home => ("browse", json!({"browseId":"FEwhat_to_watch"})),
        Page::Remote(id) => ("browse", json!({"browseId":format!("VL{id}")})),
        _ => bail!("Local page"),
    };
    let r = post(
        method,
        if token.is_empty() {
            body
        } else {
            json!({"continuation":token})
        },
        "WEB",
    )?;
    let channel = get(&r["metadata"], "channelMetadataRenderer");
    d.avatar = thumb(&channel["avatar"]["thumbnails"]);
    d.title = label(&channel["title"]);
    if d.title.is_empty() {
        d.title = label(&get(&r["metadata"], "playlistMetadataRenderer")["title"])
    }
    if d.title.is_empty() {
        d.title = label(
            get(&r["header"], "dynamicTextViewModel")
                .get("text")
                .unwrap_or(&V::Null),
        )
    }
    collect(&r, &mut d, &mut HashSet::new());
    if d.items.is_empty() && token.is_empty() && matches!(page, Page::Home) {
        let mut fallback = feed(
            &Page::Search(
                "popular videos".into(),
                Filters {
                    kind: 1,
                    date: 3,
                    sort: 2,
                    ..Default::default()
                },
            ),
            "",
        )?;
        fallback.title = "Popular this week".into();
        fallback.more.clear();
        return Ok(fallback);
    }
    if d.items.is_empty()
        && let Some(alert) = find(&r, "alertRenderer")
    {
        bail!("{}", label(&alert["text"]))
    }
    Ok(d)
}
pub fn channel_avatars(ids: Vec<String>) -> Result<Data> {
    let mut out = Data::default();
    if ids.is_empty() {
        return Ok(out);
    }
    let fetch = |id: &str| -> Option<String> {
        let browse_id = if id.starts_with('@') || id.contains('/') {
            let page = Page::Channel(id.to_owned(), String::new());
            let r = post("navigation/resolve_url", json!({"url": page.url()}), "WEB").ok()?;
            let resolved = s(&r["endpoint"]["browseEndpoint"]["browseId"]);
            if resolved.is_empty() {
                return None;
            }
            resolved
        } else {
            id.to_owned()
        };
        let r = post("browse", json!({"browseId": browse_id}), "WEB").ok()?;
        let mut avatar =
            thumb(&get(&r["metadata"], "channelMetadataRenderer")["avatar"]["thumbnails"]);
        if avatar.is_empty() {
            avatar = thumb(get(&r["header"], "sources"));
        }
        (!avatar.is_empty()).then_some(avatar)
    };
    let mut results = vec![None; ids.len()];
    std::thread::scope(|scope| {
        let chunk = ids.len().div_ceil(4).max(1);
        for (id_chunk, res_chunk) in ids.chunks(chunk).zip(results.chunks_mut(chunk)) {
            scope.spawn(move || {
                for (id, slot) in id_chunk.iter().zip(res_chunk.iter_mut()) {
                    *slot = fetch(id);
                }
            });
        }
    });
    for (id, avatar) in ids.into_iter().zip(results) {
        if let Some(thumb) = avatar {
            out.items.push(Item {
                id,
                thumb,
                is_channel: true,
                ..Default::default()
            });
        }
    }
    Ok(out)
}
pub fn related(id: &str) -> Result<Data> {
    let r = post("next", json!({"videoId":id}), "WEB")?;
    let root = &r["contents"]["twoColumnWatchNextResults"];
    let mut d = Data::default();
    collect(&root["secondaryResults"], &mut d, &mut HashSet::new());
    d.more.clear();
    for x in arr(&root["results"]["results"]["contents"]) {
        if let Some(owner) = find(x, "videoOwnerRenderer") {
            d.avatar = thumb(&owner["thumbnail"]["thumbnails"]);
        }
        if x["itemSectionRenderer"]["targetId"] == "comments-section" {
            d.more = s(&get(x, "continuationCommand")["token"])
        }
    }
    Ok(d)
}
pub fn comments(token: &str) -> Result<Data> {
    let r = post("next", json!({"continuation":token}), "WEB")?;
    let mut d = Data::default();
    for m in arr(&r["frameworkUpdates"]["entityBatchUpdate"]["mutations"]) {
        let c = &m["payload"]["commentEntityPayload"];
        let text = label(&c["properties"]["content"]);
        if !text.is_empty() {
            d.comments.push((label(&c["author"]["displayName"]), text))
        }
    }
    for a in arr(&r["onResponseReceivedEndpoints"]) {
        for x in arr(get(a, "continuationItems")) {
            if let Some(y) = x.get("continuationItemRenderer") {
                d.more = s(&get(y, "continuationCommand")["token"])
            }
            if let Some(c) = find(x, "commentRenderer") {
                d.comments
                    .push((label(&c["authorText"]), label(&c["contentText"])))
            }
        }
    }
    Ok(d)
}
// A successful opening range doesn't establish that later media can be read.
// Probe just one KiB. Only an explicit rejection justifies preparing a backup.
fn url_range_rejected(url: &str, fraction: f64) -> bool {
    let Some(length) = url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "clen")?
                .1
                .parse::<u64>()
                .ok()
        })
        .filter(|n| *n > 2048)
    else {
        return false;
    };
    let offset = ((length as f64 * fraction.clamp(0., 1.)) as u64).min(length - 1024);
    matches!(
        HTTP.get(url)
            .config()
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .header("Range", format!("bytes={offset}-{}", offset + 1023))
            .call(),
        Err(ureq::Error::StatusCode(403))
    )
}
pub fn range_rejected(streams: &Streams, fraction: f64) -> bool {
    url_range_rejected(&streams.video, fraction)
        || streams
            .audio
            .as_deref()
            .is_some_and(|a| url_range_rejected(a, fraction))
}

fn accessible(url: &str, offset: u64) -> bool {
    url.starts_with("https://")
        && HTTP
            .get(url)
            .header("Range", format!("bytes={offset}-{}", offset + 1023))
            .call()
            .is_ok_and(|r| {
                matches!(r.status().as_u16(), 200 | 206)
                    && !r
                        .headers()
                        .get("Content-Type")
                        .is_some_and(|x| x.as_bytes().starts_with(b"text/"))
            })
}
fn audio_track_matches_lang(track_id: &str, lang: &str) -> bool {
    if lang.is_empty() {
        return false;
    }
    let code = track_id
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let target = lang.to_ascii_lowercase();
    code == target || code.starts_with(&format!("{target}-"))
}
fn select_audio_format<'a>(formats: &'a [V], audio_lang: &str) -> Option<&'a V> {
    let want_dub = !audio_lang.is_empty() && audio_lang != "original";
    formats
        .iter()
        .filter(|v| {
            v["url"].as_str().is_some_and(|u| u.starts_with("https://"))
                && s(&v["mimeType"]).starts_with("audio/")
                && v["isDrc"] != true
                && !s(&v["mimeType"]).contains("iamf")
        })
        .max_by_key(|v| {
            let track = &v["audioTrack"];
            let track_id = track["id"].as_str().unwrap_or("");
            let display = track["displayName"].as_str().unwrap_or("").to_lowercase();
            let url_str = v["url"].as_str().unwrap_or("");
            let is_descriptive = track_id.ends_with(".2") || display.contains("descriptive");
            let is_auto_dub = track["isAutoDubbed"] == true
                || track_id.ends_with(".10")
                || display.contains("auto-dub")
                || url_str.contains("acont%3Ddubbed-auto")
                || url_str.contains("acont=dubbed-auto");
            let is_original = track_id.ends_with(".4")
                || display.contains("original")
                || url_str.contains("acont%3Doriginal")
                || url_str.contains("acont=original");
            let is_dubbed = is_auto_dub
                || track_id.ends_with(".3")
                || display.contains("dubbed")
                || url_str.contains("acont%3Ddubbed")
                || url_str.contains("acont=dubbed");
            let matches_lang = want_dub && audio_track_matches_lang(track_id, audio_lang);
            let not_explicitly_non_default = track["audioIsDefault"] != false;
            let is_mp4a = s(&v["mimeType"]).contains("mp4a");
            let bitrate = v["bitrate"].as_u64().unwrap_or_default();
            if want_dub {
                (
                    !is_descriptive,
                    matches_lang,
                    if matches_lang {
                        !is_auto_dub
                    } else {
                        is_original
                    },
                    !is_dubbed,
                    !is_auto_dub,
                    is_mp4a,
                    bitrate,
                )
            } else {
                // Always prefer the original voice over dubbed/auto-dubbed tracks,
                // even when InnerTube marks an English auto-dub as audioIsDefault.
                (
                    !is_descriptive,
                    is_original,
                    !is_dubbed,
                    !is_auto_dub,
                    not_explicitly_non_default,
                    is_mp4a,
                    bitrate,
                )
            }
        })
}
pub fn ytdlp_audio_selector(audio_lang: &str, m4a_only: bool) -> String {
    let valid_lang = !audio_lang.is_empty()
        && audio_lang != "original"
        && audio_lang
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if m4a_only {
        if valid_lang {
            format!(
                "ba[ext=m4a][language^={audio_lang}]/ba[ext=m4a][format_note*=original]/ba[ext=m4a][format_note!*=?dubbed]/ba[ext=m4a]"
            )
        } else {
            "ba[ext=m4a][format_note*=original]/ba[ext=m4a][format_note!*=?dubbed]/ba[ext=m4a]"
                .into()
        }
    } else if valid_lang {
        format!(
            "ba[acodec^=mp4a][language^={audio_lang}]/ba[language^={audio_lang}]/ba[acodec^=mp4a][format_note*=original]/ba[format_note*=original]/ba[acodec^=mp4a]/ba"
        )
    } else {
        "ba[acodec^=mp4a][format_note*=original]/ba[format_note*=original]/ba[acodec^=mp4a][format_note!*=?dubbed]/ba[format_note!*=?dubbed]/ba[acodec^=mp4a]/ba".into()
    }
}
fn ytdlp_url_ok(url: &str) -> bool {
    accessible(url, 0) && !url_range_rejected(url, 0.5)
}
// YouTube TVHTML5 URLs frequently return 403 for the first ~1.5-2.5s after
// yt-dlp resolves them before flipping to 206 OK. Wait briefly for the top
// candidate to activate instead of burning through lower resolutions.
fn wait_for_ytdlp_url(url: &str, max_attempts: usize) -> bool {
    for attempt in 0..max_attempts {
        if ytdlp_url_ok(url) {
            return true;
        }
        if attempt + 1 < max_attempts {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    false
}
fn ranked_ytdlp_audio(formats: &[V], audio_lang: &str) -> Vec<String> {
    let want_dub = !audio_lang.is_empty() && audio_lang != "original";
    let mut candidates: Vec<&V> = formats
        .iter()
        .filter(|f| {
            f["protocol"] == "https"
                && f["vcodec"] == "none"
                && f["acodec"] != "none"
                && f["url"].as_str().is_some_and(|u| u.starts_with("https://"))
                && !s(&f["format_id"]).contains("-drc")
        })
        .collect();
    candidates.sort_by_key(|f| {
        let note = s(&f["format_note"]).to_lowercase();
        let lang = s(&f["language"]).to_lowercase();
        let is_descriptive = note.contains("descriptive");
        let is_auto_dub = note.contains("auto-dub");
        let is_original =
            note.contains("original") || f["language_preference"].as_i64().unwrap_or(0) >= 10;
        let is_dubbed = is_auto_dub
            || note.contains("dubbed")
            || f["language_preference"].as_i64().unwrap_or(0) <= -10;
        let matches_lang = want_dub
            && (lang == audio_lang.to_ascii_lowercase()
                || lang.starts_with(&format!("{}-", audio_lang.to_ascii_lowercase())));
        let is_mp4a = s(&f["acodec"]).starts_with("mp4a");
        let abr = f["abr"].as_f64().unwrap_or_default() as u64;
        if want_dub {
            (
                !is_descriptive,
                matches_lang,
                if matches_lang {
                    !is_auto_dub
                } else {
                    is_original
                },
                !is_dubbed,
                !is_auto_dub,
                is_mp4a,
                abr,
            )
        } else {
            (
                !is_descriptive,
                is_original,
                !is_dubbed,
                !is_auto_dub,
                true,
                is_mp4a,
                abr,
            )
        }
    });
    candidates
        .into_iter()
        .rev()
        .filter_map(|f| f["url"].as_str().map(str::to_owned))
        .collect()
}
fn streams(r: &V, cap: u32, client: &str, audio_lang: &str) -> Option<Streams> {
    let height = |v: &V| v["height"].as_u64().unwrap_or_default() as u32;
    let sd = &r["streamingData"];
    let mut choices = std::collections::BTreeMap::new();
    let mut initial = None;
    // Prefer adaptiveFormats (DASH) first so we get full resolution and the
    // selected audio track (original vs dub) instead of a muxed 360p stream.
    for (key, dash) in [("adaptiveFormats", true), ("formats", false)] {
        let a = arr(&sd[key]);
        let audio = if dash {
            let Some(sound) = select_audio_format(a, audio_lang) else {
                continue;
            };
            Some(s(&sound["url"]))
        } else {
            None
        };
        let mut candidates: Vec<_> = a
            .iter()
            .filter(|v| {
                height(v) > 0 && v["url"].as_str().is_some_and(|u| u.starts_with("https://"))
            })
            .collect();
        candidates.sort_by_key(|v| {
            let mime = s(&v["mimeType"]);
            (
                height(v),
                mime.contains("avc1"),
                mime.contains("vp9"),
                v["bitrate"].as_u64(),
            )
        });
        for v in candidates.iter().rev() {
            choices.entry(height(v)).or_insert_with(|| Rendition {
                height: height(v),
                video: s(&v["url"]),
                audio: audio.clone(),
            });
        }
        if initial.is_some() {
            continue;
        }
        let Some(video) = candidates.into_iter().rev().find(|v| height(v) <= cap) else {
            continue;
        };
        let url = s(&video["url"]);
        let ok = std::thread::scope(|scope| {
            let sound = scope.spawn(|| audio.as_ref().is_none_or(|a| accessible(a, 0)));
            accessible(&url, 0) && sound.join().unwrap_or(false)
        });
        if ok {
            initial = Some((url, audio, height(video)));
        } else {
            choices.remove(&height(video));
        }
    }
    let (video, audio, height) = initial?;
    Some(Streams {
        video,
        audio,
        height,
        quality: client.into(),
        choices: std::sync::Arc::new(choices.into_values().rev().collect()),
    })
}
pub fn fallback(id: &str, cap: u32, audio_lang: &str) -> Result<Streams> {
    // Use the full yt-dlp client set first since visionos frequently 403s on
    // mid-stream seeks; fall back to visionos only if standard lookup fails.
    standard_fallback(id, cap, audio_lang).or_else(|_| {
        resolve_with(
            id,
            cap,
            "youtube:skip=hls,dash;player_client=visionos",
            audio_lang,
        )
    })
}
pub fn standard_fallback(id: &str, cap: u32, audio_lang: &str) -> Result<Streams> {
    resolve_with(id, cap, "youtube:skip=hls,dash", audio_lang)
}
fn resolve_with(id: &str, cap: u32, extractor: &str, audio_lang: &str) -> Result<Streams> {
    use std::os::windows::process::CommandExt;
    // The directory distribution avoids unpacking the runtime on every invocation.
    #[cfg(not(test))]
    let dir = std::env::current_exe()?.with_file_name("resolver");
    #[cfg(test)]
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/resolver");
    let exe = dir.join("yt-dlp.exe");
    let audio_sel = ytdlp_audio_selector(audio_lang, false);
    let fmt = format!(
        "bv[height<={cap}][vcodec^=avc1]+({audio_sel})/bv[height<={cap}]+({audio_sel})/b[height<={cap}]"
    );
    let mut cmd = std::process::Command::new(exe);
    cmd.creation_flags(0x08000000)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8:replace")
        .args([
            "--ignore-config",
            "--no-playlist",
            "--no-cache-dir",
            "--no-plugin-dirs",
            "--extractor-args",
            extractor,
            "--socket-timeout",
            "10",
            "--retries",
            "1",
            "--js-runtimes",
            "node",
            "--match-filter",
            "!is_live & !was_live",
            "--dump-json",
            "-f",
            &fmt,
        ]);
    if let Some(browser) = cookies_browser() {
        cmd.args(["--cookies-from-browser", browser]);
    }
    let output = cmd
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .output()
        .context("Cannot launch yt-dlp.exe")?;
    let info: V = match serde_json::from_slice(&output.stdout) {
        Ok(v) => v,
        Err(_) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let reason = stderr
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| l.starts_with("ERROR:"))
                .map(|l| {
                    let msg = l.trim_start_matches("ERROR:").trim();
                    if let Some((_, rest)) = msg.split_once(": ")
                        && msg.starts_with('[')
                    {
                        rest.trim()
                    } else {
                        msg
                    }
                })
                .filter(|s| !s.is_empty());
            if let Some(msg) = reason {
                let lower = msg.to_ascii_lowercase();
                if lower.contains("sign in") && cookies_browser().is_none() {
                    anyhow::bail!(
                        "YouTube asked to sign in (bot check) — set Browser cookies in Settings → Playback or retry later"
                    );
                }
                anyhow::bail!("{}", msg.chars().take(160).collect::<String>());
            }
            anyhow::bail!("No playable formats from yt-dlp");
        }
    };
    let selected = arr(&info["requested_formats"]);
    let url = |v: &V| {
        v["url"]
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .map(str::to_owned)
    };
    let formats = arr(&info["formats"]);
    // Wait briefly for YouTube's TVHTML5 CDN activation window (~1.5-2.5s) on
    // the top candidate before falling back to alternate codecs or resolutions.
    let mut audio_candidates = ranked_ytdlp_audio(formats, audio_lang);
    if let Some(sel_audio) = selected.get(1).and_then(url)
        && !audio_candidates.contains(&sel_audio)
    {
        audio_candidates.push(sel_audio);
    }
    let audio = if let Some(first) = audio_candidates.first()
        && wait_for_ytdlp_url(first, 8)
    {
        Some(first.clone())
    } else {
        audio_candidates
            .iter()
            .skip(1)
            .take(4)
            .find(|u| ytdlp_url_ok(u))
            .cloned()
            .or_else(|| audio_candidates.into_iter().next())
    };

    let mut video_candidates: Vec<((u32, bool, bool, u64), u32, String, Option<String>)> =
        Vec::new();
    for f in formats {
        if f["protocol"] != "https" || f["vcodec"] == "none" {
            continue;
        }
        let (Some(h), Some(v_url)) = (f["height"].as_u64(), url(f)) else {
            continue;
        };
        let sound = if f["acodec"] == "none" {
            if audio.is_none() {
                continue;
            }
            audio.clone()
        } else {
            None
        };
        let h = h as u32;
        let vcodec = s(&f["vcodec"]);
        let rank = (
            h,
            vcodec.starts_with("avc1"),
            vcodec.starts_with("vp9") || vcodec.starts_with("vp09"),
            f["tbr"].as_f64().unwrap_or_default() as u64,
        );
        video_candidates.push((rank, h, v_url, sound));
    }
    video_candidates.sort_by(|a, b| b.0.cmp(&a.0));

    let picked = if let Some((_, h, v_url, sound)) =
        video_candidates.iter().find(|(_, h, _, _)| *h <= cap)
        && wait_for_ytdlp_url(v_url, 10)
    {
        Some((*h, v_url.clone(), sound.clone()))
    } else {
        video_candidates
            .iter()
            .filter(|(_, h, _, _)| *h <= cap)
            .skip(1)
            .take(8)
            .find(|(_, _, v_url, _)| ytdlp_url_ok(v_url))
            .map(|(_, h, v_url, sound)| (*h, v_url.clone(), sound.clone()))
    };

    let (height, video, final_audio) = if let Some(found) = picked {
        found
    } else {
        let fallback_v = url(selected.first().unwrap_or(&info)).context("Missing stream URL")?;
        ensure!(
            wait_for_ytdlp_url(&fallback_v, 4),
            "YouTube rejected all resolved video formats (403)"
        );
        let h = info["height"]
            .as_u64()
            .context("Missing video resolution")? as u32;
        (h, fallback_v, audio.clone())
    };

    let mut choices: std::collections::BTreeMap<u32, Rendition> = std::collections::BTreeMap::new();
    for (_, h, v_url, sound) in video_candidates {
        choices.entry(h).or_insert(Rendition {
            height: h,
            video: v_url,
            audio: sound,
        });
    }
    choices.insert(
        height,
        Rendition {
            height,
            video: video.clone(),
            audio: final_audio.clone(),
        },
    );
    Ok(Streams {
        video,
        audio: final_audio,
        height,
        choices: std::sync::Arc::new(choices.into_values().rev().collect()),
        quality: "yt-dlp".into(),
    })
}
pub fn watch(
    id: &str,
    cap: u32,
    client: &str,
    cached: Option<Streams>,
    hide_shorts: bool,
    audio_lang: &str,
) -> Result<Data> {
    let mut d = Data::default();
    let mut checked_short = false;
    let first = if client == "Auto" {
        *WORKING.lock().unwrap()
    } else {
        client
    };
    let mut attempts = vec![first];
    for c in &CLIENTS[1..] {
        if *c != first {
            attempts.push(c)
        }
    }
    for c in attempts {
        let r = match post("player", json!({"videoId":id}), c) {
            Ok(v) => v,
            Err(e) => {
                d.error = e.to_string();
                continue;
            }
        };
        let v = &r["videoDetails"];
        ensure!(
            !excluded(v)
                && find(&r["microformat"], "liveBroadcastDetails").is_none()
                && (!hide_shorts || v["isShort"] != true),
            "Live videos are unavailable. Check Hide Shorts in Settings for short videos."
        );
        if v["title"].is_string() {
            d.duration = s(&v["lengthSeconds"]).parse().unwrap_or_default();
            if d.storyboard.is_none()
                && let Some(spec) =
                    r["storyboards"]["playerStoryboardSpecRenderer"]["spec"].as_str()
            {
                d.storyboard = Storyboard::parse(spec, d.duration);
            }
            // A pasted watch URL can still point to a Short. The dedicated
            // Shorts route redirects normal videos back to the watch page.
            if hide_shorts && !checked_short && d.duration <= 180.0 {
                checked_short = true;
                if let Ok(response) = HTTP
                    .head(format!("https://www.youtube.com/shorts/{id}"))
                    .config()
                    .max_redirects(0)
                    .build()
                    .call()
                {
                    ensure!(
                        !response.status().is_success(),
                        "Shorts are hidden. Turn off Hide Shorts in Settings."
                    );
                }
            }
            d.title = s(&v["title"]);
            d.description = s(&v["shortDescription"]);
            let subs = crate::subtitles::extract_tracks(&r);
            if subs.len() > d.subtitles.len() {
                d.subtitles = subs;
            }
            d.video = Some(Item {
                id: id.into(),
                title: d.title.clone(),
                channel: s(&v["author"]),
                owner: s(&v["channelId"]),
                duration: time(d.duration),
                thumb: thumb(&v["thumbnail"]["thumbnails"]),
                ..Default::default()
            });
        }
        if d.video.is_some()
            && let Some(mut st) = cached.clone()
        {
            st.select(cap.min(st.height));
            if st.height <= cap {
                d.streams = Some(st);
                d.error.clear();
                return Ok(d);
            }
        }
        if let Some(st) = streams(&r, cap, c, audio_lang) {
            *WORKING.lock().unwrap() = CLIENTS[1..]
                .iter()
                .copied()
                .find(|x| *x == c)
                .unwrap_or("IOS");
            d.streams = Some(st);
            d.error.clear();
            return Ok(d);
        }
        if d.error.is_empty() {
            d.error = s(&r["playabilityStatus"]["reason"])
        }
    }
    if d.error.is_empty() {
        d.error = "No accessible streams. Try the optional resolver in Settings.".into()
    }
    Ok(d)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_original_audio_over_english_autodub() {
        let formats = vec![
            json!({
                "url": "https://rr1.googlevideo.com/audio_en_autodub",
                "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                "bitrate": 130000,
                "audioTrack": {
                    "displayName": "English (US) (auto-dubbed)",
                    "id": "en-US.10",
                    "audioIsDefault": true,
                    "isAutoDubbed": true
                }
            }),
            json!({
                "url": "https://rr1.googlevideo.com/audio_tr_original",
                "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                "bitrate": 128000,
                "audioTrack": {
                    "displayName": "Turkish original",
                    "id": "tr.4",
                    "audioIsDefault": false
                }
            }),
            json!({
                "url": "https://rr1.googlevideo.com/audio_es_dub",
                "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                "bitrate": 128000,
                "audioTrack": {
                    "displayName": "Spanish (dubbed)",
                    "id": "es.3",
                    "audioIsDefault": false
                }
            }),
        ];
        assert_eq!(
            select_audio_format(&formats, "original").unwrap()["url"],
            "https://rr1.googlevideo.com/audio_tr_original"
        );
        assert_eq!(
            select_audio_format(&formats, "en").unwrap()["url"],
            "https://rr1.googlevideo.com/audio_en_autodub"
        );
        assert_eq!(
            select_audio_format(&formats, "es").unwrap()["url"],
            "https://rr1.googlevideo.com/audio_es_dub"
        );
        // Unavailable dub language must still fall back to original, not English auto-dub.
        assert_eq!(
            select_audio_format(&formats, "de").unwrap()["url"],
            "https://rr1.googlevideo.com/audio_tr_original"
        );
        let single = vec![json!({
            "url": "https://rr1.googlevideo.com/plain",
            "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
            "bitrate": 128000
        })];
        assert_eq!(
            select_audio_format(&single, "original").unwrap()["url"],
            "https://rr1.googlevideo.com/plain"
        );
    }
    #[test]
    fn collects_continuation_item_view_model_first_token() {
        let mut d = Data::default();
        collect(
            &json!([
                {
                    "continuationItemViewModel": {
                        "trigger": "CONTINUATION_TRIGGER_ON_ITEM_SHOWN",
                        "continuationCommand": {
                            "innertubeCommand": {
                                "continuationCommand": {
                                    "token": "REAL_PAGE_2_TOKEN"
                                }
                            }
                        }
                    }
                },
                {
                    "continuationItemViewModel": {
                        "continuationCommand": {
                            "innertubeCommand": {
                                "continuationCommand": {
                                    "token": "SECONDARY_EMPTY_TOKEN"
                                }
                            }
                        }
                    }
                }
            ]),
            &mut d,
            &mut HashSet::new(),
        );
        assert_eq!(d.more, "REAL_PAGE_2_TOKEN");
    }
    #[test]
    fn excludes() {
        let mut d = Data::default();
        collect(
            &json!([{"videoRenderer":{"videoId":"a","title":"A","navigationEndpoint":{"reelWatchEndpoint":{}}}},{"videoRenderer":{"videoId":"b","title":"B","badges":[{"style":"BADGE_STYLE_TYPE_LIVE_NOW"}]}},{"videoRenderer":{"videoId":"c","title":"C"}},{"videoRenderer":{"videoId":"d","title":"D","url":"/shorts/example"}},{"videoRenderer":{"videoId":"e","title":"Members Video","badges":[{"metadataBadgeRenderer":{"style":"BADGE_STYLE_TYPE_MEMBERS_ONLY","label":"Members only"}}]}},{"videoRenderer":{"videoId":"f","title":"Sponsor Video","badges":[{"iconType":"SPONSORSHIP_STAR"}]}}]),
            &mut d,
            &mut HashSet::new(),
        );
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].id, "c");
    }
    #[test]
    #[ignore]
    fn live() -> Result<()> {
        let p = Page::Search("rust programming".into(), Filters::default());
        let d = feed(&p, "")?;
        println!("search {} {}", d.items.len(), d.more.len());
        assert!(!d.items.is_empty());
        assert!(!feed(&p, &d.more)?.items.is_empty());
        let channels = feed(
            &Page::Search(
                "Fireship".into(),
                Filters {
                    kind: 2,
                    ..Default::default()
                },
            ),
            "",
        )?;
        assert!(channels.items.iter().any(|i| i.is_channel));
        let image = thumbnail(&d.items[0].thumb)?;
        assert!(image.resolution()[0] <= 320);
        let id = "aqz-KE-bpKQ";
        let d = watch(id, 720, "Auto", None, true, "original")?;
        println!("{} {:?}", d.title, d.streams.as_ref().map(|x| &x.quality));
        ensure!(d.streams.is_some(), "{}", d.error);
        let board = d.storyboard.as_ref().context("missing storyboard")?;
        let (url, uv) = board.tile(165.);
        let sheet = thumbnail(&url)?;
        ensure!(sheet.resolution()[0] as f32 * uv.width() >= 48.);
        assert_ne!(url, board.tile(0.).0);
        println!("preview sheet {:?} tile {:?}", sheet.resolution(), uv);

        let d = related(id)?;
        ensure!(!d.avatar.is_empty(), "missing owner picture");
        let _ = thumbnail(&d.avatar)?;
        println!("related {} {}", d.items.len(), d.more.len());
        let c = comments(&d.more)?;
        println!("comments {} {}", c.comments.len(), c.more.len());
        assert!(!c.comments.is_empty());
        assert!(!comments(&c.more)?.comments.is_empty());
        let mut profile = crate::store::Profile::default();
        profile.seeds.push(id.into());
        profile.watched.insert(d.items[0].id.clone(), true);
        let recs = home(profile, vec!["watercolor".into()])?;
        assert_eq!(recs.title, "For you");
        assert!(!recs.items.iter().any(|v| v.id == d.items[0].id));
        for p in [
            Page::Channel("@Fireship".into(), String::new()),
            Page::Channel("@Fireship".into(), "rust".into()),
            Page::Home,
            Page::Remote("PLu0W_9lII9agICnT8t4iYVSZ3eykIAOME".into()),
        ] {
            let d = feed(&p, "")?;
            println!("{p:?} {} {} {}", d.title, d.items.len(), d.more.len());
            assert!(!d.items.is_empty());
        }
        Ok(())
    }
}

pub fn home(profile: crate::store::Profile, topics: Vec<String>) -> Result<Data> {
    // Keep related results and wider interests in separate pools so agreement
    // between several very similar seeds cannot crowd out discovery.
    let mut ranked = std::collections::HashMap::<String, (i32, Item)>::new();
    if topics.is_empty() && profile.seeds.is_empty() {
        return feed(&Page::Home, "");
    }
    let mut pools: [Vec<Item>; crate::store::TOPIC_LIMIT + 1] = Default::default();
    let discover = |query: &str| {
        feed(
            &Page::Search(
                query.into(),
                Filters {
                    kind: 1,
                    ..Default::default()
                },
            ),
            "",
        )
        .map(|d| d.items)
        .unwrap_or_default()
    };
    std::thread::scope(|scope| {
        // One pool per keyword, plus history. Limit search concurrency to four.
        let searches: Vec<_> = pools[1..]
            .chunks_mut(3)
            .zip(topics.chunks(3))
            .map(|(slots, queries)| {
                scope.spawn(move || {
                    for (slot, q) in slots.iter_mut().zip(queries) {
                        *slot = discover(q);
                    }
                })
            })
            .collect();
        let tasks: Vec<_> = profile
            .seeds
            .iter()
            .map(|id| scope.spawn(move || related(id)))
            .collect();
        for (index, task) in tasks.into_iter().enumerate() {
            let Ok(Ok(d)) = task.join() else { continue };
            for (rank, i) in d.items.into_iter().enumerate() {
                if profile.watched.contains_key(&i.id) {
                    continue;
                }
                let affinity = profile
                    .channels
                    .get(&i.channel)
                    .copied()
                    .unwrap_or_default()
                    .min(5);
                let score =
                    100 - (rank.min(40) as i32) * 2 - 6 * index as i32 + 4 * affinity as i32;
                ranked.entry(i.id.clone()).or_insert((0, i)).0 += score;
            }
        }
        for job in searches {
            let _ = job.join();
        }
    });
    if ranked.is_empty() && pools.iter().all(Vec::is_empty) {
        return feed(&Page::Home, "");
    }
    let mut entries: Vec<_> = ranked.into_values().collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    pools[0] = entries.into_iter().map(|x| x.1).collect();
    let weights: Vec<_> = topics.iter().map(|q| profile.boosted.contains(q)).collect();
    let items = mix_weighted(pools, &profile, &weights);
    if items.is_empty() {
        return feed(&Page::Home, "");
    }
    Ok(Data {
        title: match (topics.is_empty(), profile.seeds.is_empty()) {
            (true, _) => "Based on your history",
            (_, true) => "Your interests",
            _ => "For you",
        }
        .into(),
        items,
        ..Default::default()
    })
}

/// Fast incremental batch for Discover infinite scroll: runs at most 3 requests
/// in a single parallel wave (~0.6–1.0s) instead of re-fetching all 10+ Home pools.
pub fn home_more(
    profile: crate::store::Profile,
    topics: Vec<String>,
    extra_seeds: Vec<String>,
) -> Result<Data> {
    let mut pools: [Vec<Item>; 4] = Default::default();
    let seeds: Vec<String> = extra_seeds
        .into_iter()
        .chain(profile.seeds.iter().cloned())
        .filter(|id| id.len() == 11)
        .take(if topics.is_empty() { 3 } else { 1 })
        .collect();
    let chosen_topics: Vec<String> = topics.into_iter().take(2).collect();
    if seeds.is_empty() && chosen_topics.is_empty() {
        return feed(
            &Page::Search(
                "trending videos".into(),
                Filters {
                    kind: 1,
                    date: 3,
                    ..Default::default()
                },
            ),
            "",
        );
    }
    std::thread::scope(|scope| {
        let mut seed_tasks = Vec::new();
        for id in &seeds {
            seed_tasks.push(scope.spawn(move || related(id).map(|d| d.items).unwrap_or_default()));
        }
        let mut topic_tasks = Vec::new();
        for q in &chosen_topics {
            topic_tasks.push(scope.spawn(move || {
                feed(
                    &Page::Search(
                        q.clone(),
                        Filters {
                            kind: 1,
                            ..Default::default()
                        },
                    ),
                    "",
                )
                .map(|d| d.items)
                .unwrap_or_default()
            }));
        }
        let mut idx = 0usize;
        for task in seed_tasks {
            if idx < pools.len()
                && let Ok(list) = task.join()
            {
                pools[idx] = list;
                idx += 1;
            }
        }
        for task in topic_tasks {
            if idx < pools.len()
                && let Ok(list) = task.join()
            {
                pools[idx] = list;
                idx += 1;
            }
        }
    });
    let items = mix_weighted(pools, &profile, &[]);
    Ok(Data {
        items,
        ..Default::default()
    })
}

#[cfg(test)]
fn mix<const N: usize>(pools: [Vec<Item>; N], profile: &crate::store::Profile) -> Vec<Item> {
    mix_weighted(pools, profile, &[])
}
fn mix_weighted<const N: usize>(
    pools: [Vec<Item>; N],
    profile: &crate::store::Profile,
    weights: &[bool],
) -> Vec<Item> {
    let mut sources = pools.map(Vec::into_iter);
    let mut seen = HashSet::new();
    let mut counts = std::collections::HashMap::<String, usize>::new();
    let mut results = Vec::new();
    loop {
        let before = results.len();
        for (n, source) in sources.iter_mut().enumerate() {
            for _ in 0..if n > 0 && weights.get(n - 1) == Some(&true) {
                2
            } else {
                1
            } {
                for item in source.by_ref() {
                    if item.is_channel
                        || item.is_playlist
                        || profile.watched.contains_key(&item.id)
                        || !seen.insert(item.id.clone())
                    {
                        continue;
                    }
                    if !item.channel.is_empty() {
                        let count = counts.entry(item.channel.clone()).or_default();
                        if *count >= 2 {
                            continue;
                        }
                        *count += 1;
                    }
                    results.push(item);
                    if results.len() == 36 {
                        return results;
                    }
                    break;
                }
            }
        }
        if results.len() == before {
            return results;
        }
    }
}

#[test]
fn wider_topics_get_space() {
    let pool = |channel: &str| {
        (0..6)
            .map(|n| Item {
                id: format!("{channel}{n}"),
                channel: channel.into(),
                ..Default::default()
            })
            .collect()
    };
    let items = mix(
        [
            pool("state machines"),
            pool("survival"),
            pool("game dev"),
            pool("indie games"),
        ],
        &Default::default(),
    );
    assert_eq!(items.len(), 8);
    assert_eq!(
        items
            .iter()
            .take(4)
            .map(|i| i.channel.as_str())
            .collect::<Vec<_>>(),
        ["state machines", "survival", "game dev", "indie games"]
    );
}

#[test]
fn parses_channel_sort_chips_and_playlist_lockups() {
    let payload = json!({
        "contents": {
            "twoColumnBrowseResultsRenderer": {
                "tabs": [
                    {
                        "tabRenderer": {
                            "title": "Videos",
                            "selected": true,
                            "content": {
                                "richGridRenderer": {
                                    "header": {
                                        "chipBarViewModel": {
                                            "chips": [
                                                {
                                                    "chipViewModel": {
                                                        "text": "Latest",
                                                        "tapCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "tok_latest" }
                                                            }
                                                        }
                                                    }
                                                },
                                                {
                                                    "chipViewModel": {
                                                        "text": "Popular",
                                                        "tapCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "tok_popular" }
                                                            }
                                                        }
                                                    }
                                                },
                                                {
                                                    "chipViewModel": {
                                                        "text": "Oldest",
                                                        "tapCommand": {
                                                            "innertubeCommand": {
                                                                "continuationCommand": { "token": "tok_oldest" }
                                                            }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    },
                    {
                        "tabRenderer": {
                            "title": "Playlists",
                            "endpoint": {
                                "browseEndpoint": {
                                    "params": "EglwbGF5bGlzdHPyBgoKCEIGCgIQaCIA",
                                    "canonicalBaseUrl": "/@example/playlists"
                                }
                            }
                        }
                    }
                ]
            }
        }
    });
    let mut data = Data::default();
    extract_channel_meta(&payload, &mut data);
    assert_eq!(data.playlists_params, "EglwbGF5bGlzdHPyBgoKCEIGCgIQaCIA");
    assert_eq!(
        data.sort_chips,
        vec![
            ("Latest".into(), "tok_latest".into()),
            ("Popular".into(), "tok_popular".into()),
            ("Oldest".into(), "tok_oldest".into()),
        ]
    );

    let pl_lockup = json!({
        "contentId": "PL12345",
        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
        "contentImage": {
            "collectionThumbnailViewModel": {
                "primaryThumbnail": {
                    "thumbnailViewModel": {
                        "image": { "sources": [{ "url": "https://i.ytimg.com/vi/abc/hqdefault.jpg", "width": 480 }] },
                        "overlays": [{
                            "thumbnailOverlayBadgeViewModel": {
                                "thumbnailBadges": [{
                                    "thumbnailBadgeViewModel": { "text": "14 videos" }
                                }]
                            }
                        }]
                    }
                }
            }
        },
        "metadata": {
            "lockupMetadataViewModel": {
                "title": { "content": "EA FC 25 Kariyeri" }
            }
        }
    });
    let parsed = item(&pl_lockup, "lockupViewModel").expect("playlist lockup");
    assert!(parsed.is_playlist);
    assert_eq!(parsed.id, "PL12345");
    assert_eq!(parsed.title, "EA FC 25 Kariyeri");
    assert_eq!(parsed.duration, "14 videos");
    assert_eq!(parsed.page(), Page::Remote("PL12345".into()));
}

use anyhow::{Context, Result, ensure};
use serde_json::Value as V;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const SUBTITLE_LANGS: [(&str, &str); 3] =
    [("off", "Off"), ("en", "English"), ("tr", "Turkish")];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackSource {
    Url(String),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub lang: String,
    pub label: String,
    pub auto: bool,
    pub source: TrackSource,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Default, Clone, Debug)]
pub struct SavedSubtitles {
    pub en_path: String,
    pub en_auto: bool,
    pub tr_path: String,
    pub tr_auto: bool,
}

pub fn lang_name(code: &str) -> &'static str {
    match code {
        "en" => "English",
        "tr" => "Turkish",
        _ => "Off",
    }
}

pub fn track_label(code: &str, auto: bool) -> String {
    let base = lang_name(code);
    if auto {
        format!("{base} (auto)")
    } else {
        base.to_owned()
    }
}

fn lang_matches(raw: &str, target: &str) -> bool {
    let code = raw.trim().to_ascii_lowercase();
    code == target || code.starts_with(&format!("{target}-"))
}

fn with_vtt_format(base_url: &str) -> String {
    if base_url.contains("fmt=") {
        base_url.to_owned()
    } else if base_url.contains('?') {
        format!("{base_url}&fmt=vtt")
    } else {
        format!("{base_url}?fmt=vtt")
    }
}

/// Extract available English (`en`) and Turkish (`tr`) subtitle tracks from an
/// InnerTube `player` JSON payload, preferring manual captions over auto-generated (`asr`).
pub fn extract_tracks(r: &V) -> Vec<Track> {
    let Some(list) = r["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array()
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for target in ["en", "tr"] {
        let best = list
            .iter()
            .filter(|t| {
                t["baseUrl"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("https://"))
                    && t["languageCode"]
                        .as_str()
                        .is_some_and(|c| lang_matches(c, target))
            })
            .max_by_key(|t| {
                let is_auto = t["kind"].as_str() == Some("asr");
                let exact = t["languageCode"]
                    .as_str()
                    .is_some_and(|c| c.eq_ignore_ascii_case(target));
                (!is_auto, exact)
            });
        if let Some(t) = best
            && let Some(base_url) = t["baseUrl"].as_str()
        {
            let auto = t["kind"].as_str() == Some("asr");
            out.push(Track {
                lang: target.to_owned(),
                label: track_label(target, auto),
                auto,
                source: TrackSource::Url(with_vtt_format(base_url)),
            });
        }
    }
    out
}

fn fetch_url_text(url: &str) -> Result<String> {
    ensure!(url.starts_with("https://"), "Subtitle URL must be HTTPS");
    let mut resp = ureq::get(url)
        .header("User-Agent", "Ember")
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call()
        .context("Failed to fetch subtitles")?;
    let text = resp
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_string()?;
    crate::usage::add_browse(text.len() as u64);
    Ok(text)
}

pub fn load_track(track: &Track) -> Result<Vec<Cue>> {
    let raw = match &track.source {
        TrackSource::Url(url) => fetch_url_text(url)?,
        TrackSource::File(path) => {
            let meta = fs::metadata(path)?;
            ensure!(meta.len() <= 4 * 1024 * 1024, "Subtitle file is too large");
            fs::read_to_string(path)?
        }
    };
    Ok(parse_vtt(&raw))
}

/// Download available English and Turkish subtitles for `video_id` into `meta_dir`
/// (preferring manual captions with auto-generated fallback). Best-effort: returns
/// whichever languages succeeded without failing the video download.
pub fn download_offline_subtitles(video_id: &str, meta_dir: &Path) -> SavedSubtitles {
    let mut saved = SavedSubtitles::default();
    if fs::create_dir_all(meta_dir).is_err() {
        return saved;
    }
    let tracks = crate::api::caption_tracks(video_id);
    for track in tracks {
        let TrackSource::Url(url) = &track.source else {
            continue;
        };
        let Ok(raw) = fetch_url_text(url) else {
            continue;
        };
        if parse_vtt(&raw).is_empty() {
            continue;
        }
        let suffix = if track.auto { ".auto.vtt" } else { ".vtt" };
        let file_name = format!("{video_id}.{}{suffix}", track.lang);
        let dest = meta_dir.join(&file_name);
        let tmp = meta_dir.join(format!("{file_name}.tmp"));
        if fs::write(&tmp, raw.as_bytes()).is_ok() && fs::rename(&tmp, &dest).is_ok() {
            // Remove any stale alternate (e.g. old .auto.vtt if manual is now available).
            let other = meta_dir.join(format!(
                "{video_id}.{}{}",
                track.lang,
                if track.auto { ".vtt" } else { ".auto.vtt" }
            ));
            let _ = fs::remove_file(other);
            let path_str = dest.to_string_lossy().into_owned();
            if track.lang == "en" {
                saved.en_path = path_str;
                saved.en_auto = track.auto;
            } else if track.lang == "tr" {
                saved.tr_path = path_str;
                saved.tr_auto = track.auto;
            }
        }
    }
    saved
}

/// Discover locally saved English and Turkish subtitle files for an offline MP4.
/// Checks `.meta/<id>.<lang>[.auto].vtt` first, then sidecar `<stem>.<lang>.(vtt|srt)`.
pub fn discover_local_tracks(downloads_dir: &Path, file_name: &str, video_id: &str) -> Vec<Track> {
    let meta_dir = downloads_dir.join(".meta");
    let stem = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = Vec::new();
    for lang in ["en", "tr"] {
        let mut found: Option<(PathBuf, bool)> = None;
        if !video_id.is_empty() {
            let manual = meta_dir.join(format!("{video_id}.{lang}.vtt"));
            let auto = meta_dir.join(format!("{video_id}.{lang}.auto.vtt"));
            if manual.is_file() {
                found = Some((manual, false));
            } else if auto.is_file() {
                found = Some((auto, true));
            }
        }
        if found.is_none() && !stem.is_empty() {
            for ext in ["vtt", "srt"] {
                let candidate = downloads_dir.join(format!("{stem}.{lang}.{ext}"));
                if candidate.is_file() {
                    found = Some((candidate, false));
                    break;
                }
            }
        }
        if let Some((path, auto)) = found {
            out.push(Track {
                lang: lang.to_owned(),
                label: track_label(lang, auto),
                auto,
                source: TrackSource::File(path),
            });
        }
    }
    out
}

fn parse_timestamp(raw: &str) -> Option<f64> {
    let token = raw.split_whitespace().next()?.trim().replace(',', ".");
    let parts: Vec<&str> = token.split(':').collect();
    match parts.as_slice() {
        [m, s] => {
            let mins: f64 = m.parse().ok()?;
            let secs: f64 = s.parse().ok()?;
            Some(mins * 60. + secs)
        }
        [h, m, s] => {
            let hrs: f64 = h.parse().ok()?;
            let mins: f64 = m.parse().ok()?;
            let secs: f64 = s.parse().ok()?;
            Some(hrs * 3600. + mins * 60. + secs)
        }
        _ => None,
    }
}

fn strip_tags_and_entities(line: &str) -> String {
    let mut no_tags = String::with_capacity(line.len());
    let mut in_tag = false;
    for ch in line.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => no_tags.push(ch),
            _ => {}
        }
    }
    let decoded = no_tags
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");
    // Decode common numeric HTML entities like &#39; or &#x27;
    let mut out = String::with_capacity(decoded.len());
    let mut rest = decoded.as_str();
    while let Some(idx) = rest.find("&#") {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 2..];
        if let Some(semi) = after.find(';') {
            let num = &after[..semi];
            let parsed = if let Some(hex) = num.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                num.parse::<u32>().ok()
            };
            if let Some(ch) = parsed.and_then(char::from_u32) {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push_str("&#");
        rest = after;
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse WebVTT (and SRT) subtitles into clean, de-duplicated cues.
pub fn parse_vtt(raw: &str) -> Vec<Cue> {
    let normalized = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues: Vec<Cue> = Vec::new();
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(ts_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        if ts_idx > 0 {
            let head = lines[0].trim();
            if head.starts_with("NOTE") || head.starts_with("STYLE") || head.starts_with("REGION") {
                continue;
            }
        }
        let Some((lhs, rhs)) = lines[ts_idx].split_once("-->") else {
            continue;
        };
        let (Some(start), Some(end)) = (parse_timestamp(lhs), parse_timestamp(rhs)) else {
            continue;
        };
        if end <= start {
            continue;
        }
        let mut cleaned_lines: Vec<String> = Vec::new();
        for line in &lines[ts_idx + 1..] {
            let text = strip_tags_and_entities(line);
            if !text.is_empty() && cleaned_lines.last().is_none_or(|prev| prev != &text) {
                cleaned_lines.push(text);
            }
        }
        if cleaned_lines.is_empty() {
            continue;
        }
        let text = cleaned_lines.join("\n");
        // YouTube auto-generated VTT emits 10ms bridge cues duplicating the prior line.
        if let Some(prev) = cues.last_mut() {
            if prev.text == text && start <= prev.end + 0.05 {
                prev.end = prev.end.max(end);
                continue;
            }
            let prev_last = prev.text.lines().last().unwrap_or("");
            if (end - start) < 0.05 && prev_last == text {
                continue;
            }
            if prev.end > start {
                prev.end = start;
            }
        }
        cues.push(Cue { start, end, text });
    }
    cues
}

pub fn active_text(cues: &[Cue], pos: f64) -> Option<String> {
    if cues.is_empty() {
        return None;
    }
    let mut lines: Vec<&str> = Vec::new();
    for cue in cues {
        if cue.start > pos {
            break;
        }
        if cue.start <= pos && pos < cue.end {
            for line in cue.text.lines() {
                if !line.is_empty() && !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_manual_over_auto_for_en_and_tr() {
        let payload = json!({
            "captions": {
                "playerCaptionsTracklistRenderer": {
                    "captionTracks": [
                        {
                            "baseUrl": "https://www.youtube.com/api/timedtext?v=1&lang=en&kind=asr",
                            "languageCode": "en",
                            "kind": "asr"
                        },
                        {
                            "baseUrl": "https://www.youtube.com/api/timedtext?v=1&lang=en",
                            "languageCode": "en"
                        },
                        {
                            "baseUrl": "https://www.youtube.com/api/timedtext?v=1&lang=tr&kind=asr",
                            "languageCode": "tr",
                            "kind": "asr"
                        },
                        {
                            "baseUrl": "https://www.youtube.com/api/timedtext?v=1&lang=de",
                            "languageCode": "de"
                        }
                    ]
                }
            }
        });
        let tracks = extract_tracks(&payload);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].lang, "en");
        assert!(!tracks[0].auto);
        assert_eq!(tracks[0].label, "English");
        assert_eq!(
            tracks[0].source,
            TrackSource::Url("https://www.youtube.com/api/timedtext?v=1&lang=en&fmt=vtt".into())
        );
        assert_eq!(tracks[1].lang, "tr");
        assert!(tracks[1].auto);
        assert_eq!(tracks[1].label, "Turkish (auto)");
    }

    #[test]
    fn parses_vtt_srt_and_youtube_rolling_autocaptions() {
        let vtt = "\u{feff}WEBVTT\nKind: captions\nLanguage: en\n\n\
            00:00:01.000 --> 00:00:03.000 align:start position:0%\n\
            Hello<00:00:01.500><c> world &amp; friends</c>\n\n\
            00:00:03.000 --> 00:00:03.010\n\
            Hello world & friends\n\n\
            00:00:03.010 --> 00:00:05.500\n\
            Hello world &amp; friends\n\
            Second line &#39;ok&#39;\n";
        let cues = parse_vtt(vtt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Hello world & friends");
        assert_eq!(
            active_text(&cues, 2.0).as_deref(),
            Some("Hello world & friends")
        );
        assert_eq!(
            active_text(&cues, 4.0).as_deref(),
            Some("Hello world & friends\nSecond line 'ok'")
        );
        assert_eq!(active_text(&cues, 6.0), None);

        let srt = "1\r\n00:01:02,500 --> 00:01:05,000\r\nMerhaba dünya\r\n";
        let srt_cues = parse_vtt(srt);
        assert_eq!(srt_cues.len(), 1);
        assert!((srt_cues[0].start - 62.5).abs() < 0.001);
        assert_eq!(srt_cues[0].text, "Merhaba dünya");
    }

    #[test]
    fn discovers_local_manual_over_auto_subtitles() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ember-subs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let meta = dir.join(".meta");
        fs::create_dir_all(&meta)?;
        fs::write(
            meta.join("aqz-KE-bpKQ.en.vtt"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n",
        )?;
        fs::write(
            meta.join("aqz-KE-bpKQ.en.auto.vtt"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nAuto\n",
        )?;
        fs::write(
            meta.join("aqz-KE-bpKQ.tr.auto.vtt"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nSelam\n",
        )?;
        let tracks = discover_local_tracks(&dir, "Big Buck Bunny [aqz-KE-bpKQ].mp4", "aqz-KE-bpKQ");
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].lang, "en");
        assert!(!tracks[0].auto);
        assert_eq!(tracks[1].lang, "tr");
        assert!(tracks[1].auto);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

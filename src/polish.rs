use crate::{model::*, store::Undo};
use anyhow::{Context as _, Result, bail, ensure};
use eframe::egui::*;
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::Duration,
};

pub const REPO: &str = "Jisakai/Ember";
pub const RELEASES_URL: &str = "https://github.com/Jisakai/Ember/releases/latest";

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub html_url: String,
    pub setup_url: Option<String>,
    pub setup_sha256_url: Option<String>,
    pub portable_url: Option<String>,
    pub portable_sha256_url: Option<String>,
}
impl Release {
    pub fn has_package(&self) -> bool {
        self.setup_url.is_some() || self.portable_url.is_some()
    }
}

pub enum UpdateEvent {
    Checked(Result<Option<Release>, String>),
    Progress(String),
    ReadyToRestart,
    Failed(String),
}

#[derive(Default)]
pub struct Extra {
    pub undo: Option<Undo>,
    pub closed: VecDeque<Page>,
    pub queue: VecDeque<Item>,
    pub theater: bool,
    pub pip: bool,
    pub skip_deadline: Option<std::time::Instant>,
    pub skip_feedback: Option<(std::time::Instant, f64)>,
    pub filter: String,
    pub updates: Option<Receiver<UpdateEvent>>,
    pub available_release: Option<Release>,
    pub updating: bool,
    pub status: String,
    pub reset: bool,
    pub confirm_reset_usage: bool,
    pub media: Option<crate::media::Session>,
    pub media_failed: bool,
    pub click: Option<std::time::Instant>,
    pub ambient: Option<TextureHandle>,
    pub ambient_time: f64,
}
pub fn chapters(desc: &str, len: f64) -> Vec<(f64, String)> {
    let mut out = Vec::new();
    for line in desc.lines().take(500) {
        let Some((code, label)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let parts = code.trim_matches(['[', ']']).split(':').collect::<Vec<_>>();
        if !(2..=3).contains(&parts.len())
            || parts
                .iter()
                .any(|p| p.is_empty() || p.len() > 3 || !p.bytes().all(|x| x.is_ascii_digit()))
        {
            continue;
        }
        let mut t = 0.;
        for (n, p) in parts.iter().enumerate() {
            let v = p.parse::<u32>().unwrap();
            if n > 0 && v >= 60 {
                t = len;
                break;
            }
            t = t * 60. + v as f64;
        }
        let name = label.trim_start_matches([' ', '-', '–', '—']);
        if t < len && !name.is_empty() && out.last().is_none_or(|(s, _)| *s < t) {
            out.push((t, name.chars().take(90).collect()));
        }
    }
    out
}

fn parse_version(v: &str) -> Option<Vec<u32>> {
    let core = v
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?;
    let nums: Vec<u32> = core
        .split('.')
        .map(str::parse::<u32>)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    (!nums.is_empty()).then_some(nums)
}

pub fn is_newer(latest_tag: &str, current: &str) -> bool {
    let (Some(mut a), Some(mut b)) = (parse_version(latest_tag), parse_version(current)) else {
        return false;
    };
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a > b
}

fn trusted_github_url(url: &str) -> bool {
    url::Url::parse(url).ok().is_some_and(|u| {
        u.scheme() == "https"
            && u.host_str().is_some_and(|h| {
                h == "github.com"
                    || h.ends_with(".github.com")
                    || h == "githubusercontent.com"
                    || h.ends_with(".githubusercontent.com")
            })
    })
}

pub fn check_release() -> std::result::Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = ureq::get(&url)
        .header("User-Agent", "Ember")
        .header("Accept", "application/vnd.github+json")
        .config()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .call();
    let mut resp = match response {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(404)) => return Err("No releases published yet".into()),
        Err(_) => return Err("Update check failed".into()),
    };
    let r: serde_json::Value = resp
        .body_mut()
        .read_json()
        .map_err(|_| "Invalid release response".to_owned())?;
    let tag = r["tag_name"]
        .as_str()
        .ok_or_else(|| "Missing release version".to_owned())?;
    if !is_newer(tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let html_url = r["html_url"]
        .as_str()
        .filter(|u| trusted_github_url(u))
        .unwrap_or(RELEASES_URL)
        .to_owned();
    let mut setup_url = None;
    let mut setup_sha256_url = None;
    let mut portable_url = None;
    let mut portable_sha256_url = None;
    if let Some(assets) = r["assets"].as_array() {
        for asset in assets {
            let name = asset["name"].as_str().unwrap_or("").to_ascii_lowercase();
            let Some(dl) = asset["browser_download_url"]
                .as_str()
                .filter(|u| trusted_github_url(u))
            else {
                continue;
            };
            if name.ends_with(".exe") && name.contains("setup") {
                setup_url = Some(dl.to_owned());
            } else if name.ends_with(".exe.sha256") && name.contains("setup") {
                setup_sha256_url = Some(dl.to_owned());
            } else if name.ends_with(".zip") && name.contains("windows") {
                portable_url = Some(dl.to_owned());
            } else if name.ends_with(".zip.sha256") && name.contains("windows") {
                portable_sha256_url = Some(dl.to_owned());
            }
        }
    }
    Ok(Some(Release {
        tag: tag.to_owned(),
        html_url,
        setup_url,
        setup_sha256_url,
        portable_url,
        portable_sha256_url,
    }))
}

fn sha256_hex(mut reader: impl Read) -> Result<String> {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let compress = |h: &mut [u32; 8], block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, val) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(val);
        }
    };
    let mut buf = [0u8; 64];
    let mut len = 0usize;
    let mut total_bits = 0u64;
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        total_bits = total_bits.wrapping_add((n as u64) * 8);
        let mut slice = &chunk[..n];
        while !slice.is_empty() {
            let take = (64 - len).min(slice.len());
            buf[len..len + take].copy_from_slice(&slice[..take]);
            len += take;
            slice = &slice[take..];
            if len == 64 {
                compress(&mut h, &buf);
                len = 0;
            }
        }
    }
    buf[len] = 0x80;
    len += 1;
    if len > 56 {
        buf[len..64].fill(0);
        compress(&mut h, &buf);
        len = 0;
    }
    buf[len..56].fill(0);
    buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
    compress(&mut h, &buf);
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(out, "{word:08x}");
    }
    Ok(out)
}

fn download_file(
    url: &str,
    dest: &Path,
    tag: &str,
    tx: &Sender<UpdateEvent>,
    ctx: &Context,
) -> Result<()> {
    ensure!(trusted_github_url(url), "Untrusted update download host");
    let mut resp = ureq::get(url)
        .header("User-Agent", "Ember")
        .config()
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .call()
        .context("Failed to download update")?;
    let total = resp
        .headers()
        .get("Content-Length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    let mut file = fs::File::create(dest)?;
    let mut reader = resp
        .body_mut()
        .with_config()
        .limit(256 * 1024 * 1024)
        .reader();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_pct = 101u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        downloaded += n as u64;
        if let Some(total) = total.filter(|&t| t > 0) {
            let pct = (downloaded * 100 / total).min(100);
            if pct != last_pct {
                last_pct = pct;
                let _ = tx.send(UpdateEvent::Progress(format!("Downloading {tag}… {pct}%")));
                ctx.request_repaint();
            }
        } else {
            let mb = downloaded / (1024 * 1024);
            if mb != last_pct {
                last_pct = mb;
                let _ = tx.send(UpdateEvent::Progress(format!("Downloading {tag}… {mb} MB")));
                ctx.request_repaint();
            }
        }
    }
    file.flush()?;
    Ok(())
}

fn verify_sha256(file_path: &Path, sha_url: &str) -> Result<()> {
    ensure!(trusted_github_url(sha_url), "Untrusted checksum host");
    let text = ureq::get(sha_url)
        .header("User-Agent", "Ember")
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call()?
        .body_mut()
        .read_to_string()?;
    let expected = text
        .split_whitespace()
        .next()
        .context("Empty checksum file")?
        .to_ascii_lowercase();
    ensure!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256 checksum"
    );
    let actual = sha256_hex(fs::File::open(file_path)?)?;
    ensure!(actual == expected, "Update checksum verification failed");
    Ok(())
}

fn is_installed_exe(exe: &Path) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let installed = PathBuf::from(local).join("Programs").join("Ember");
    exe.parent().is_some_and(|dir| {
        dir.to_string_lossy()
            .eq_ignore_ascii_case(&installed.to_string_lossy())
    })
}

fn find_extracted_root(stage: &Path) -> Option<PathBuf> {
    if stage.join("ember.exe").is_file() {
        return Some(stage.to_path_buf());
    }
    for entry in fs::read_dir(stage).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("ember.exe").is_file() {
            return Some(p);
        }
    }
    None
}

pub fn install_release(release: &Release, tx: &Sender<UpdateEvent>, ctx: &Context) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().context("Cannot locate current executable")?;
    let installed = is_installed_exe(&exe);
    let work = std::env::temp_dir().join("Ember-Update");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;

    if (installed || release.portable_url.is_none())
        && let Some(setup_url) = &release.setup_url
    {
        let installer = work.join("Ember-Setup-x64.exe");
        download_file(setup_url, &installer, &release.tag, tx, ctx)?;
        if let Some(sha_url) = &release.setup_sha256_url {
            let _ = tx.send(UpdateEvent::Progress("Verifying update…".into()));
            ctx.request_repaint();
            verify_sha256(&installer, sha_url)?;
        }
        let _ = tx.send(UpdateEvent::Progress("Starting installer…".into()));
        ctx.request_repaint();
        std::process::Command::new(&installer)
            .args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
            .spawn()
            .context("Failed to launch update installer")?;
        return Ok(());
    }

    let Some(portable_url) = &release.portable_url else {
        bail!("No downloadable package in this release");
    };
    let archive = work.join("Ember-Windows-x64.zip");
    download_file(portable_url, &archive, &release.tag, tx, ctx)?;
    if let Some(sha_url) = &release.portable_sha256_url {
        let _ = tx.send(UpdateEvent::Progress("Verifying update…".into()));
        ctx.request_repaint();
        verify_sha256(&archive, sha_url)?;
    }
    let _ = tx.send(UpdateEvent::Progress("Extracting update…".into()));
    ctx.request_repaint();
    let stage = work.join("stage");
    fs::create_dir_all(&stage)?;
    let status = std::process::Command::new("tar.exe")
        .creation_flags(0x08000000)
        .args(["-xf"])
        .arg(&archive)
        .arg("-C")
        .arg(&stage)
        .status()
        .context("Failed to run tar.exe")?;
    ensure!(status.success(), "Failed to extract update archive");
    let source = find_extracted_root(&stage).context("Update archive is missing ember.exe")?;
    let target = exe
        .parent()
        .context("Cannot determine Ember folder")?
        .to_path_buf();
    let script = concat!(
        "Wait-Process -Id $env:EMBER_PID -ErrorAction SilentlyContinue; ",
        "Start-Sleep -Milliseconds 300; ",
        "Copy-Item -Path (Join-Path $env:EMBER_SRC '*') -Destination $env:EMBER_DST -Recurse -Force; ",
        "Start-Process -FilePath (Join-Path $env:EMBER_DST 'ember.exe'); ",
        "Remove-Item -Path $env:EMBER_WORK -Recurse -Force -ErrorAction SilentlyContinue"
    );
    std::process::Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .env("EMBER_PID", std::process::id().to_string())
        .env("EMBER_SRC", &source)
        .env("EMBER_DST", &target)
        .env("EMBER_WORK", &work)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .spawn()
        .context("Failed to start portable updater")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chapter_boundaries() {
        let c = chapters(
            "0:00 Intro\n00:18 - Demo\n0:99 Invalid\n0:12 Repeat\n1:01:02 End",
            4000.,
        );
        assert_eq!(
            c,
            vec![
                (0., "Intro".into()),
                (18., "Demo".into()),
                (3662., "End".into())
            ]
        );
    }
    #[test]
    fn version_comparison() {
        assert!(is_newer("v1.5.1", "1.5.0"));
        assert!(is_newer("v2.0", "1.9.9"));
        assert!(!is_newer("v1.5", "1.5.0"));
        assert!(!is_newer("v1.5.0", "1.5.0"));
        assert!(!is_newer("v1.4.9", "1.5.0"));
    }
    #[test]
    fn sha256_vectors() {
        assert_eq!(
            sha256_hex(&b""[..]).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(&b"abc"[..]).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

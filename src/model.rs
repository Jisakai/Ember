use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Page {
    #[default]
    Home,
    Search(String, Filters),
    Channel(String, String),
    Watch(String),
    Remote(String),
    Subscriptions,
    Playlists,
    Downloads,
    Offline(String),
    List(i64, String),
    History,
    Settings,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Filters {
    pub kind: usize,
    pub date: usize,
    pub length: usize,
    pub sort: usize,
}
impl Page {
    pub fn label(&self) -> &str {
        match self {
            Self::Home => "Home",
            Self::Search(q, _) if !q.is_empty() => q,
            Self::Search(..) => "Search",
            Self::Channel(..) => "Channel",
            Self::Watch(_) => "Watch",
            Self::Remote(_) => "Playlist",
            Self::Subscriptions => "Subscriptions",
            Self::Playlists => "Playlists",
            Self::Downloads => "Downloads",
            Self::Offline(name) => name.trim_end_matches(".mp4"),
            Self::List(_, s) => s,
            Self::History => "History",
            Self::Settings => "Settings",
        }
    }
    pub fn url(&self) -> String {
        let path = match self {
            Self::Home => "".into(),
            Self::Watch(id) => format!("watch?v={id}"),
            Self::Remote(id) => format!("playlist?list={id}"),
            Self::Channel(id, _) if id.starts_with('@') || id.contains('/') => id.clone(),
            Self::Channel(id, _) => format!("channel/{id}"),
            Self::Search(q, _) => format!(
                "results?search_query={}",
                url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>()
            ),
            _ => return String::new(),
        };
        format!("https://www.youtube.com/{path}")
    }
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let url = Url::parse(&if raw.contains("://") {
            raw.into()
        } else {
            format!("https://{raw}")
        })
        .ok()?;
        if !matches!(url.scheme(), "https" | "http") {
            return None;
        }
        let host = url.host_str()?;
        let seg: Vec<_> = url.path_segments()?.collect();
        let arg = |name: &str| {
            url.query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
        };
        let valid = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|x| x.is_ascii_alphanumeric() || x == b'_' || x == b'-')
        };
        let watch = |s: &str| (s.len() == 11 && valid(s)).then(|| Self::Watch(s.into()));
        if matches!(host, "youtu.be" | "www.youtu.be") {
            return watch(seg[0]);
        }
        if host != "youtube.com" && !host.ends_with(".youtube.com") {
            return None;
        }
        match seg.as_slice() {
            ["watch", ..] => watch(&arg("v")?),
            ["embed" | "v" | "shorts", id, ..] => watch(id),
            ["playlist", ..] => arg("list").filter(|id| valid(id)).map(Self::Remote),
            ["channel", id, ..] if valid(id) => Some(Self::Channel(id.to_string(), String::new())),
            [kind @ ("c" | "user"), id, ..] if !id.is_empty() => {
                Some(Self::Channel(format!("{kind}/{id}"), String::new()))
            }
            [id, ..] if id.starts_with('@') && id.len() > 1 => {
                Some(Self::Channel(id.to_string(), String::new()))
            }
            ["results", ..] => Some(Self::Search(arg("search_query")?, Filters::default())),
            [""] => Some(Self::Home),
            _ => None,
        }
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    #[serde(default)]
    pub short: bool,
    /// Last working recovery quality, stored with history, never a signed URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_height: Option<u32>,
    #[serde(skip)]
    pub progress: f32,
    pub id: String,
    pub title: String,
    pub channel: String,
    pub owner: String,
    pub thumb: String,
    pub duration: String,
    pub info: String,
    pub is_channel: bool,
    #[serde(default)]
    pub is_playlist: bool,
}
impl Item {
    pub fn page(&self) -> Page {
        if self.is_channel {
            Page::Channel(self.id.clone(), String::new())
        } else if self.is_playlist {
            Page::Remote(self.id.clone())
        } else {
            Page::Watch(self.id.clone())
        }
    }
}
pub fn time(seconds: f64) -> String {
    let n = seconds as u64;
    if n >= 3600 {
        format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
    } else {
        format!("{}:{:02}", n / 60, n % 60)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        for s in [
            "youtu.be/aqz-KE-bpKQ?t=32",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ",
            "www.youtube.com/embed/aqz-KE-bpKQ",
            "youtube.com/shorts/aqz-KE-bpKQ",
        ] {
            assert_eq!(Page::parse(s), Some(Page::Watch("aqz-KE-bpKQ".into())))
        }
        for s in [
            "youtube.com/live/aqz-KE-bpKQ",
            "notyoutube.com/watch?v=aqz-KE-bpKQ",
            "youtube.com@evil.com/watch?v=aqz-KE-bpKQ",
        ] {
            assert!(Page::parse(s).is_none())
        }
        for s in [
            "youtube.com/@channel",
            "youtube.com/user/example",
            "youtube.com/playlist?list=PLabc",
        ] {
            let p = Page::parse(s).unwrap();
            assert_eq!(Page::parse(&p.url()), Some(p))
        }
    }
}

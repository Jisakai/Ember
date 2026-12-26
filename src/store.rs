use crate::model::*;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub speed: f64,
    pub ambient: bool,
    pub compact: bool,
    pub hide_watched: bool,
    pub hide_shorts: bool,
    pub boosted: Vec<String>,
    pub ignored: Vec<String>,
    pub blocked: Vec<String>,
    pub updates: bool,
    pub restore: bool,
    pub session: Vec<Page>,
    pub origin: Option<[f32; 2]>,
    pub quality: u32,
    pub audio_lang: String,
    pub yt_lang: String,
    pub cookies_browser: String,
    pub subtitle_lang: String,
    pub reduced: bool,
    pub light: bool,
    pub solid: bool,
    pub backdrop: String,
    pub sidebar_new_tab: bool,
    pub background_audio: bool,
    pub background_video: bool,
    pub miniplayer: bool,
    pub miniplayer_width: f32,
    pub miniplayer_pos: Option<[f32; 2]>,
    pub remember: bool,
    pub fallback: bool,
    pub prepare_recent: bool,
    pub borderless_video: bool,
    pub client: String,
    pub sidebar: bool,
    pub personalized: bool,
    pub keywords: Vec<String>,
    pub maximized: bool,
    pub size: [f32; 2],
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.65,
            speed: 1.,
            ambient: false,
            compact: false,
            hide_watched: true,
            hide_shorts: true,
            boosted: vec![],
            ignored: vec![],
            blocked: vec![],
            updates: false,
            restore: false,
            session: vec![],
            origin: None,
            quality: 1080,
            audio_lang: "original".into(),
            yt_lang: "en".into(),
            cookies_browser: "off".into(),
            subtitle_lang: "off".into(),
            reduced: false,
            light: false,
            solid: false,
            backdrop: String::new(),
            sidebar_new_tab: true,
            background_audio: true,
            background_video: false,
            miniplayer: true,
            miniplayer_width: 320.,
            miniplayer_pos: None,
            remember: true,
            fallback: true,
            prepare_recent: true,
            borderless_video: true,
            client: "Auto".into(),
            sidebar: true,
            personalized: true,
            keywords: Vec::new(),
            maximized: true,
            size: [1280., 800.],
        }
    }
}
pub const TOPIC_LIMIT: usize = 10;
impl Settings {
    pub fn backdrop_mode(&self) -> &str {
        match self.backdrop.as_str() {
            "wallpaper" => "wallpaper",
            "solid" => "solid",
            "acrylic" => "acrylic",
            _ if self.solid => "solid",
            _ => "acrylic",
        }
    }
    pub fn set_backdrop_mode(&mut self, mode: &str) {
        self.backdrop = mode.to_owned();
        self.solid = mode == "solid";
    }
    // Keep the unfinished phrase editable when a comma-separated list is pasted.
    pub fn commit_keywords(&mut self, draft: &mut String, submit: bool) {
        let end = if submit {
            draft.len()
        } else if let Some(i) = draft.rfind(',') {
            i + 1
        } else {
            return;
        };
        let chunk: String = draft.drain(..end).collect();
        for phrase in chunk.split(',') {
            let keyword = phrase.split_whitespace().collect::<Vec<_>>().join(" ");
            if !keyword.is_empty()
                && !self
                    .keywords
                    .iter()
                    .any(|k| k.to_lowercase() == keyword.to_lowercase())
            {
                self.keywords.push(keyword);
            }
        }
    }
    pub fn topics(&self, offset: usize) -> Vec<String> {
        let n = self.keywords.len();
        if n == 0 {
            return vec![];
        }
        self.keywords
            .iter()
            .cycle()
            .skip(offset % n)
            .take(n.min(TOPIC_LIMIT))
            .cloned()
            .collect()
    }
}
pub enum Undo {
    History(String, String, i64, f64, f64),
    Playlist(i64, String, String, i64),
    Ignore(String),
    Block(String),
}
pub struct Store {
    db: Connection,
    path: PathBuf,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineMeta {
    pub file: String,
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub duration: String,
    pub thumb_path: String,
    pub sub_en: String,
    pub sub_en_auto: bool,
    pub sub_tr: String,
    pub sub_tr_auto: bool,
}
#[derive(Default)]
pub struct Profile {
    pub boosted: Vec<String>,
    pub seeds: Vec<String>,
    pub watched: HashMap<String, bool>,
    pub channels: HashMap<String, u32>,
}
impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let db = Connection::open(dir.join("library.sqlite3"))?;
        db.execute_batch("PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS subscriptions(id TEXT PRIMARY KEY,title TEXT NOT NULL,thumb TEXT NOT NULL DEFAULT '');
 CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE COLLATE NOCASE NOT NULL);
 CREATE TABLE IF NOT EXISTS playlist_items(list INTEGER REFERENCES playlists ON DELETE CASCADE,id TEXT,data TEXT,rank INTEGER,PRIMARY KEY(list,id));
 CREATE TABLE IF NOT EXISTS history(id TEXT PRIMARY KEY,data TEXT,watched_at INTEGER,position_sec REAL,duration_sec REAL);
 CREATE TABLE IF NOT EXISTS cache(key TEXT PRIMARY KEY,data TEXT,expires INTEGER);
 CREATE TABLE IF NOT EXISTS offline_lists(id INTEGER PRIMARY KEY,name TEXT UNIQUE COLLATE NOCASE NOT NULL,rank INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS offline_list_items(list INTEGER REFERENCES offline_lists ON DELETE CASCADE,file TEXT NOT NULL,rank INTEGER NOT NULL,PRIMARY KEY(list,file));
 CREATE TABLE IF NOT EXISTS offline_meta(file TEXT PRIMARY KEY,video_id TEXT NOT NULL DEFAULT '',title TEXT NOT NULL DEFAULT '',channel TEXT NOT NULL DEFAULT '',duration TEXT NOT NULL DEFAULT '',thumb_path TEXT NOT NULL DEFAULT '',sub_en TEXT NOT NULL DEFAULT '',sub_en_auto INTEGER NOT NULL DEFAULT 0,sub_tr TEXT NOT NULL DEFAULT '',sub_tr_auto INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS data_usage(bucket TEXT PRIMARY KEY,stream INTEGER NOT NULL DEFAULT 0,download INTEGER NOT NULL DEFAULT 0,browse INTEGER NOT NULL DEFAULT 0);
 DELETE FROM cache WHERE expires<unixepoch();")?;
        let has_thumb = db
            .prepare("PRAGMA table_info(subscriptions)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(std::result::Result::ok)
            .any(|col| col == "thumb");
        if !has_thumb {
            db.execute(
                "ALTER TABLE subscriptions ADD COLUMN thumb TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        let has_list_rank = db
            .prepare("PRAGMA table_info(offline_lists)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(std::result::Result::ok)
            .any(|col| col == "rank");
        if !has_list_rank {
            db.execute(
                "ALTER TABLE offline_lists ADD COLUMN rank INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
            db.execute(
                "UPDATE offline_lists SET rank = (SELECT COUNT(*) FROM offline_lists o2 WHERE lower(o2.name) < lower(offline_lists.name) OR (lower(o2.name) = lower(offline_lists.name) AND o2.id <= offline_lists.id))",
                [],
            )?;
        }
        Ok(Self {
            db,
            path: dir.join("settings.json"),
        })
    }
    pub fn settings(&self) -> Settings {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, s: &Settings) -> Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
        std::fs::rename(tmp, &self.path)?;
        Ok(())
    }
    pub fn save_resume(&self, id: &str, s: &crate::api::Streams) -> Result<()> {
        if let Some((sealed, until)) = crate::resume::seal(id, s) {
            self.db.execute(
                "INSERT OR REPLACE INTO cache(key,data,expires) VALUES('stream:'||?1,?2,?3)",
                params![id, sealed, i64::try_from(until)?],
            )?;
            self.db.execute(
                "DELETE FROM cache WHERE key LIKE 'stream:%' AND rowid NOT IN
                (SELECT rowid FROM cache WHERE key LIKE 'stream:%' ORDER BY rowid DESC LIMIT 8)",
                [],
            )?;
        }
        Ok(())
    }
    pub fn resume_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.db.query_row("SELECT data FROM cache WHERE key='stream:'||?1 AND expires>unixepoch() AND length(data)<=524288",[id],|row|row.get(0)).ok()
    }
    pub fn forget_resume(&self, id: &str) {
        let _ = self
            .db
            .execute("DELETE FROM cache WHERE key='stream:'||?1", [id]);
    }
    pub fn clear_resume(&self) -> Result<()> {
        self.db
            .execute("DELETE FROM cache WHERE key LIKE 'stream:%'", [])?;
        Ok(())
    }
    pub fn clear_history(&self) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        self.db.execute("DELETE FROM history", [])?;
        self.clear_resume()?;
        tx.commit()?;
        Ok(())
    }
    pub fn flush_usage(&self) -> Result<()> {
        let delta = crate::usage::take_pending();
        self.record_usage_delta(delta)
    }
    pub(crate) fn record_usage_delta(&self, delta: crate::usage::UsageTotals) -> Result<()> {
        if delta.is_zero() {
            return Ok(());
        }
        let today: String = self.db.query_row(
            "SELECT 'day:' || strftime('%Y-%m-%d', 'now', 'localtime')",
            [],
            |r| r.get(0),
        )?;
        let tx = self.db.unchecked_transaction()?;
        for bucket in ["total", today.as_str()] {
            tx.execute(
                "INSERT INTO data_usage(bucket,stream,download,browse) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(bucket) DO UPDATE SET
                   stream = stream + excluded.stream,
                   download = download + excluded.download,
                   browse = browse + excluded.browse",
                params![
                    bucket,
                    delta.stream as i64,
                    delta.download as i64,
                    delta.browse as i64,
                ],
            )?;
        }
        tx.execute(
            "DELETE FROM data_usage WHERE bucket LIKE 'day:%' AND bucket <> ?1",
            [today.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn usage_snapshot(&self) -> crate::usage::UsageSnapshot {
        let _ = self.flush_usage();
        let read_bucket = |bucket: &str| -> crate::usage::UsageTotals {
            self.db
                .query_row(
                    "SELECT stream,download,browse FROM data_usage WHERE bucket=?1",
                    [bucket],
                    |r| {
                        Ok(crate::usage::UsageTotals {
                            stream: r.get::<_, i64>(0)?.max(0) as u64,
                            download: r.get::<_, i64>(1)?.max(0) as u64,
                            browse: r.get::<_, i64>(2)?.max(0) as u64,
                        })
                    },
                )
                .unwrap_or_default()
        };
        let today_key: String = self
            .db
            .query_row(
                "SELECT 'day:' || strftime('%Y-%m-%d', 'now', 'localtime')",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();
        crate::usage::UsageSnapshot {
            session: crate::usage::session(),
            today: read_bucket(&today_key),
            all_time: read_bucket("total"),
        }
    }
    pub fn reset_usage(&self) -> Result<()> {
        crate::usage::reset_session();
        self.db.execute("DELETE FROM data_usage", [])?;
        Ok(())
    }
    pub fn subscribed(&self, id: &str) -> bool {
        self.db
            .query_row("SELECT 1 FROM subscriptions WHERE id=?", [id], |_| Ok(()))
            .is_ok()
    }
    pub fn toggle(&self, id: &str, title: &str, thumb: &str) -> Result<()> {
        if self.subscribed(id) {
            self.db
                .execute("DELETE FROM subscriptions WHERE id=?", [id])?;
        } else {
            self.db.execute(
                "INSERT INTO subscriptions(id,title,thumb) VALUES(?,?,?)",
                [id, title, thumb],
            )?;
        }
        Ok(())
    }
    pub fn set_subscription_thumb(&self, id: &str, thumb: &str) -> Result<()> {
        if !thumb.is_empty() {
            self.db
                .execute("UPDATE subscriptions SET thumb=? WHERE id=?", [thumb, id])?;
        }
        Ok(())
    }
    pub fn offline_lists(&self) -> Result<Vec<(i64, String)>> {
        Ok(self
            .db
            .prepare("SELECT id,name FROM offline_lists ORDER BY rank ASC, id ASC")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn create_offline_list(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Enter a list name");
        self.db.execute(
            "INSERT INTO offline_lists(name, rank) VALUES(?1, (SELECT COALESCE(MAX(rank), 0) + 1 FROM offline_lists))",
            [name],
        )?;
        Ok(self.db.last_insert_rowid())
    }
    pub fn reorder_offline_list(&self, list_id: i64, target_index: usize) -> Result<()> {
        let mut lists = self.offline_lists()?;
        let Some(from) = lists.iter().position(|(id, _)| *id == list_id) else {
            return Ok(());
        };
        let item = lists.remove(from);
        let to = target_index.min(lists.len());
        lists.insert(to, item);
        let tx = self.db.unchecked_transaction()?;
        for (idx, (id, _)) in lists.iter().enumerate() {
            tx.execute(
                "UPDATE offline_lists SET rank=?1 WHERE id=?2",
                params![idx as i64 + 1, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn find_or_create_offline_list(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        let name = if name.is_empty() { "Playlist" } else { name };
        if let Some(id) = self
            .db
            .query_row(
                "SELECT id FROM offline_lists WHERE name = ? COLLATE NOCASE",
                [name],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        {
            return Ok(id);
        }
        self.create_offline_list(name)
    }
    pub fn rename_offline_list(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Enter a list name");
        self.db.execute(
            "UPDATE offline_lists SET name=? WHERE id=?",
            params![name, id],
        )?;
        Ok(())
    }
    pub fn delete_offline_list(&self, id: i64) -> Result<()> {
        self.db
            .execute("DELETE FROM offline_lists WHERE id=?", [id])?;
        Ok(())
    }
    pub fn offline_list_files(&self, list: i64) -> Result<Vec<String>> {
        Ok(self
            .db
            .prepare("SELECT file FROM offline_list_items WHERE list=? ORDER BY rank, file COLLATE NOCASE")?
            .query_map([list], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn offline_list_memberships(&self) -> Result<HashMap<i64, Vec<String>>> {
        let mut map: HashMap<i64, Vec<String>> = HashMap::new();
        let mut st = self.db.prepare(
            "SELECT list,file FROM offline_list_items ORDER BY rank, file COLLATE NOCASE",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let list: i64 = r.get(0)?;
            let file: String = r.get(1)?;
            map.entry(list).or_default().push(file);
        }
        Ok(map)
    }
    pub fn add_to_offline_list(&self, list: i64, file: &str) -> Result<bool> {
        let changed = self.db.execute(
            "INSERT OR IGNORE INTO offline_list_items SELECT ?1,?2,COALESCE(MAX(rank),0)+1 FROM offline_list_items WHERE list=?1",
            params![list, file],
        )?;
        Ok(changed > 0)
    }
    pub fn remove_from_offline_list(&self, list: i64, file: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM offline_list_items WHERE list=? AND file=?",
            params![list, file],
        )?;
        Ok(())
    }
    pub fn move_offline_list_item(&self, list: i64, file: &str, dir: i64) -> Result<()> {
        if dir == 0 {
            return self.remove_from_offline_list(list, file);
        }
        let tx = self.db.unchecked_transaction()?;
        let rank: i64 = tx.query_row(
            "SELECT rank FROM offline_list_items WHERE list=? AND file=?",
            params![list, file],
            |r| r.get(0),
        )?;
        let next: Option<i64> = tx
            .query_row(
                "SELECT rank FROM offline_list_items WHERE list=?1 AND (rank-?2)*?3>0 ORDER BY abs(rank-?2) LIMIT 1",
                params![list, rank, dir],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(n) = next {
            tx.execute(
                "UPDATE offline_list_items SET rank=CASE rank WHEN ?2 THEN ?3 ELSE ?2 END WHERE list=?1 AND rank IN (?2,?3)",
                params![list, rank, n],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn reorder_offline_list_item(
        &self,
        list: i64,
        file: &str,
        target_index: usize,
    ) -> Result<()> {
        let mut files = self.offline_list_files(list)?;
        let Some(from) = files.iter().position(|f| f == file) else {
            return Ok(());
        };
        let item = files.remove(from);
        let to = target_index.min(files.len());
        files.insert(to, item);
        let tx = self.db.unchecked_transaction()?;
        for (idx, f) in files.iter().enumerate() {
            tx.execute(
                "UPDATE offline_list_items SET rank=?1 WHERE list=?2 AND file=?3",
                params![idx as i64 + 1, list, f],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn delete_offline_file(&self, file: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute("DELETE FROM offline_list_items WHERE file=?", [file])?;
        tx.execute("DELETE FROM offline_meta WHERE file=?", [file])?;
        tx.commit()?;
        Ok(())
    }
    pub fn save_offline_meta(&self, m: &OfflineMeta) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO offline_meta(file,video_id,title,channel,duration,thumb_path,sub_en,sub_en_auto,sub_tr,sub_tr_auto)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                m.file,
                m.video_id,
                m.title,
                m.channel,
                m.duration,
                m.thumb_path,
                m.sub_en,
                i64::from(m.sub_en_auto),
                m.sub_tr,
                i64::from(m.sub_tr_auto),
            ],
        )?;
        Ok(())
    }
    pub fn offline_meta_map(&self) -> Result<HashMap<String, OfflineMeta>> {
        let mut out = HashMap::new();
        let mut st = self.db.prepare(
            "SELECT file,video_id,title,channel,duration,thumb_path,sub_en,sub_en_auto,sub_tr,sub_tr_auto FROM offline_meta",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let m = OfflineMeta {
                file: r.get(0)?,
                video_id: r.get(1)?,
                title: r.get(2)?,
                channel: r.get(3)?,
                duration: r.get(4)?,
                thumb_path: r.get(5)?,
                sub_en: r.get(6)?,
                sub_en_auto: r.get::<_, i64>(7)? != 0,
                sub_tr: r.get(8)?,
                sub_tr_auto: r.get::<_, i64>(9)? != 0,
            };
            out.insert(m.file.clone(), m);
        }
        Ok(out)
    }
    pub fn offline_meta_for(&self, file: &str) -> Option<OfflineMeta> {
        self.db
            .query_row(
                "SELECT file,video_id,title,channel,duration,thumb_path,sub_en,sub_en_auto,sub_tr,sub_tr_auto FROM offline_meta WHERE file=?",
                [file],
                |r| {
                    Ok(OfflineMeta {
                        file: r.get(0)?,
                        video_id: r.get(1)?,
                        title: r.get(2)?,
                        channel: r.get(3)?,
                        duration: r.get(4)?,
                        thumb_path: r.get(5)?,
                        sub_en: r.get(6)?,
                        sub_en_auto: r.get::<_, i64>(7)? != 0,
                        sub_tr: r.get(8)?,
                        sub_tr_auto: r.get::<_, i64>(9)? != 0,
                    })
                },
            )
            .ok()
    }
    pub fn lists(&self) -> Result<Vec<(i64, String)>> {
        Ok(self
            .db
            .prepare("SELECT id,name FROM playlists ORDER BY name")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn create(&self, name: &str) -> Result<i64> {
        anyhow::ensure!(!name.trim().is_empty(), "Enter a playlist name");
        self.db
            .execute("INSERT INTO playlists(name) VALUES(?)", [name.trim()])?;
        Ok(self.db.last_insert_rowid())
    }
    pub fn add(&self, list: i64, item: &Item) -> Result<()> {
        self.db.execute("INSERT OR IGNORE INTO playlist_items SELECT ?1,?2,?3,COALESCE(MAX(rank),0)+1 FROM playlist_items WHERE list=?1",params![list,item.id,serde_json::to_string(item)?])?;
        Ok(())
    }
    pub fn edit(&self, list: i64, id: &str, dir: i64) -> Result<()> {
        if dir == 0 {
            self.db.execute(
                "DELETE FROM playlist_items WHERE list=? AND id=?",
                params![list, id],
            )?;
        } else {
            let tx = self.db.unchecked_transaction()?;
            let rank: i64 = tx.query_row(
                "SELECT rank FROM playlist_items WHERE list=? AND id=?",
                params![list, id],
                |r| r.get(0),
            )?;
            let next:Option<i64>=tx.query_row("SELECT rank FROM playlist_items WHERE list=?1 AND (rank-?2)*?3>0 ORDER BY abs(rank-?2) LIMIT 1",params![list,rank,dir],|r|r.get(0)).optional()?;
            if let Some(n) = next {
                tx.execute("UPDATE playlist_items SET rank=CASE rank WHEN ?2 THEN ?3 ELSE ?2 END WHERE list=?1 AND rank IN (?2,?3)",params![list,rank,n])?;
            }
            tx.commit()?;
        }
        Ok(())
    }
    pub fn reorder_playlist_item(&self, list: i64, id: &str, target_index: usize) -> Result<()> {
        let mut ids: Vec<String> = self
            .db
            .prepare("SELECT id FROM playlist_items WHERE list=? ORDER BY rank")?
            .query_map([list], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let Some(from) = ids.iter().position(|x| x == id) else {
            return Ok(());
        };
        let item = ids.remove(from);
        let to = target_index.min(ids.len());
        ids.insert(to, item);
        let tx = self.db.unchecked_transaction()?;
        for (idx, item_id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE playlist_items SET rank=?1 WHERE list=?2 AND id=?3",
                params![idx as i64 + 1, list, item_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn items(&self, p: &Page) -> Result<Vec<Item>> {
        if *p == Page::Subscriptions {
            return Ok(self
                .db
                .prepare("SELECT id,title,thumb FROM subscriptions ORDER BY title COLLATE NOCASE")?
                .query_map([], |r| {
                    Ok(Item {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        thumb: r.get(2)?,
                        is_channel: true,
                        ..Default::default()
                    })
                })?
                .collect::<rusqlite::Result<_>>()?);
        }
        let (sql, n) = match p {
            Page::List(id, _) => (
                "SELECT data,0,0 FROM playlist_items WHERE list=? ORDER BY rank",
                *id,
            ),
            Page::History | Page::Home => (
                "SELECT data,position_sec,duration_sec FROM history WHERE (?1=0 OR (position_sec>0 AND position_sec<duration_sec*0.95)) ORDER BY watched_at DESC,rowid DESC LIMIT CASE ?1 WHEN 1 THEN 4 ELSE -1 END",
                i64::from(*p == Page::Home),
            ),
            _ => return Ok(vec![]),
        };
        let mut st = self.db.prepare(sql)?;
        let mut rows = st.query([n])?;
        let mut items = vec![];
        while let Some(r) = rows.next()? {
            let mut i: Item = serde_json::from_str(&r.get::<_, String>(0)?)?;
            let pos: f64 = r.get(1)?;
            let duration: f64 = r.get(2)?;
            if duration > 0. {
                i.progress = (pos / duration).clamp(0., 1.) as f32;
                i.info = if pos >= duration * 0.95 {
                    "Watched".into()
                } else {
                    format!("{} left", time(duration - pos))
                }
            }
            items.push(i);
        }
        Ok(items)
    }
    pub fn watched(&self, id: &str) -> bool {
        self.db
            .query_row(
                "SELECT position_sec>=duration_sec*0.95 FROM history WHERE id=?",
                [id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }
    pub fn cache_size(&self) -> i64 {
        self.db
            .query_row(
                "SELECT coalesce(sum(length(data)),0) FROM cache WHERE key LIKE 'stream:%'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }
    pub fn history_change(&self, i: &Item, watched: bool) -> Result<Option<Undo>> {
        let tx = self.db.unchecked_transaction()?;
        let old = self
            .db
            .query_row(
                "SELECT data,watched_at,position_sec,duration_sec FROM history WHERE id=?",
                [&i.id],
                |r| {
                    Ok(Undo::History(
                        i.id.clone(),
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                    ))
                },
            )
            .optional()?;
        if watched {
            self.record(i, 1., 1.)?;
        } else {
            self.db.execute("DELETE FROM history WHERE id=?", [&i.id])?;
        }
        self.db
            .execute("DELETE FROM cache WHERE key='stream:'||?", [&i.id])?;
        tx.commit()?;
        Ok(old)
    }
    pub fn remove_item(&self, list: i64, id: &str) -> Result<Undo> {
        let u = self.db.query_row(
            "SELECT data,rank FROM playlist_items WHERE list=? AND id=?",
            params![list, id],
            |r| Ok(Undo::Playlist(list, id.into(), r.get(0)?, r.get(1)?)),
        )?;
        self.edit(list, id, 0)?;
        Ok(u)
    }
    pub fn undo(&self, u: Undo, p: &mut Settings) -> Result<()> {
        match u {
            Undo::History(id, data, at, pos, len) => {
                self.db.execute(
                    "INSERT OR REPLACE INTO history VALUES(?,?,?,?,?)",
                    params![id, data, at, pos, len],
                )?;
            }
            Undo::Playlist(list, id, data, rank) => {
                self.db.execute(
                    "INSERT OR IGNORE INTO playlist_items VALUES(?,?,?,?)",
                    params![list, id, data, rank],
                )?;
            }
            Undo::Ignore(id) => p.ignored.retain(|x| x != &id),
            Undo::Block(id) => p.blocked.retain(|x| x != &id),
        }
        Ok(())
    }
    pub fn record(&self, i: &Item, pos: f64, duration: f64) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO history VALUES(?,?,unixepoch(),?,?)",
            params![i.id, serde_json::to_string(i)?, pos, duration],
        )?;
        Ok(())
    }
    pub fn resume_point(&self, id: &str) -> (f64, Option<u32>) {
        self.db.query_row(
            "SELECT position_sec,data FROM history WHERE id=? AND position_sec<duration_sec*0.95",
            [id], |r| {
                let height=serde_json::from_str::<Item>(&r.get::<_,String>(1)?).ok().and_then(|i|i.recovery_height);
                Ok((r.get(0)?,height))
            }).unwrap_or_default()
    }
    #[cfg(test)]
    pub fn position(&self, id: &str) -> f64 {
        self.resume_point(id).0
    }
    pub fn profile(&self) -> Result<Profile> {
        let mut p = Profile::default();
        let mut st=self.db.prepare("SELECT data,position_sec,duration_sec FROM history ORDER BY watched_at DESC,rowid DESC LIMIT 500")?;
        let mut rows = st.query([])?;
        let mut owners = std::collections::HashSet::new();
        while let Some(r) = rows.next()? {
            let item: Item = serde_json::from_str(&r.get::<_, String>(0)?)?;
            let t: f64 = r.get(1)?;
            let len: f64 = r.get(2)?;
            p.watched.insert(item.id.clone(), t >= len * 0.95);
            if t < 15f64.min(len * 0.2) {
                continue;
            }
            *p.channels.entry(item.channel.clone()).or_default() += 1;
            if p.seeds.len() < 3 && owners.insert(item.owner) {
                p.seeds.push(item.id)
            }
        }
        Ok(p)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keywords() {
        let mut prefs = Settings::default();
        assert!(prefs.topics(0).is_empty());
        let mut draft = "ceramics, trail  running, , CERAMICS,猫, jazz".to_owned();
        prefs.commit_keywords(&mut draft, false);
        assert_eq!(draft, " jazz");
        assert_eq!(prefs.topics(0), ["ceramics", "trail running", "猫"]);
        prefs.commit_keywords(&mut draft, true);
        assert!(draft.is_empty());
        assert_eq!(prefs.topics(3), ["jazz", "ceramics", "trail running", "猫"]);
        prefs.keywords.remove(1);
        assert_eq!(prefs.topics(0), ["ceramics", "猫", "jazz"]);
        prefs.keywords = (0..12).map(|n| n.to_string()).collect();
        assert_eq!(prefs.topics(0).len(), 10);
        assert_eq!(prefs.topics(10)[..3], ["10", "11", "0"]);
    }
    #[test]
    fn library() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "ember-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let db = Store::open(&path)?;
        let a = Item {
            id: "a".into(),
            ..Default::default()
        };
        let b = Item {
            id: "b".into(),
            ..Default::default()
        };
        let n = db.create("Favorites")?;
        let p = Page::List(n, "Favorites".into());
        db.add(n, &a)?;
        db.add(n, &b)?;
        db.add(n, &a)?;
        db.edit(n, "b", -1)?;
        assert_eq!(db.items(&p)?[0].id, "b");
        db.edit(n, "b", 0)?;
        assert_eq!(db.items(&p)?.len(), 1);
        db.toggle("test", "Test", "https://yt3.ggpht.com/avatar")?;
        assert!(db.subscribed("test"));
        assert_eq!(
            db.items(&Page::Subscriptions)?[0].thumb,
            "https://yt3.ggpht.com/avatar"
        );
        db.set_subscription_thumb("test", "https://yt3.ggpht.com/avatar2")?;
        assert_eq!(
            db.items(&Page::Subscriptions)?[0].thumb,
            "https://yt3.ggpht.com/avatar2"
        );
        db.toggle("test", "Test", "")?;
        db.record(&a, 25., 100.)?;
        db.record(&b, 99., 100.)?;
        drop(db);
        let db = Store::open(&path)?;
        assert_eq!(db.position("a"), 25.);
        assert_eq!(db.position("b"), 0.);
        assert_eq!(db.items(&Page::Home)?.len(), 1);
        db.db.execute(
            "INSERT INTO cache VALUES('stream:a',x'0102',unixepoch()+60)",
            [],
        )?;
        assert!(db.resume_bytes("a").is_some());
        let mut prefs = Settings::default();
        let undo = db.history_change(&a, false)?.unwrap();
        assert_eq!(db.items(&Page::History)?.len(), 1);
        assert!(db.resume_bytes("a").is_none() && db.watched("b"));
        db.undo(undo, &mut prefs)?;
        assert_eq!(db.position("a"), 25.);
        let u = db.remove_item(n, "a")?;
        assert!(db.items(&p)?.is_empty());
        db.undo(u, &mut prefs)?;
        db.clear_history()?;
        assert!(db.resume_bytes("a").is_none());
        assert_eq!(db.position("a"), 0.);
        assert_eq!(db.items(&p)?.len(), 1);
        let mut prefs: Settings = serde_json::from_str(r#"{"volume":0.4}"#)?;
        assert!(prefs.remember && !prefs.light && prefs.audio_lang == "original");
        prefs.keywords.push("kites".into());
        prefs.light = true;
        db.save(&prefs)?;
        assert!(db.settings().light);
        assert_eq!(db.settings().keywords, ["kites"]);
        drop(db);
        std::fs::remove_file(path.join("settings.json"))?;
        std::fs::remove_file(path.join("library.sqlite3"))?;
        std::fs::remove_dir(path)?;
        Ok(())
    }
    #[test]
    fn migrates_legacy_subscriptions_table() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "ember-migrate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir_all(&path)?;
        {
            let legacy = Connection::open(path.join("library.sqlite3"))?;
            legacy.execute_batch(
                "CREATE TABLE subscriptions(id TEXT PRIMARY KEY,title TEXT NOT NULL);
                 INSERT INTO subscriptions VALUES('UC123','Legacy Channel');",
            )?;
        }
        let db = Store::open(&path)?;
        let subs = db.items(&Page::Subscriptions)?;
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].id, "UC123");
        assert_eq!(subs[0].title, "Legacy Channel");
        assert!(subs[0].thumb.is_empty());
        db.set_subscription_thumb("UC123", "https://yt3.ggpht.com/legacy")?;
        assert_eq!(
            db.items(&Page::Subscriptions)?[0].thumb,
            "https://yt3.ggpht.com/legacy"
        );
        drop(db);
        std::fs::remove_file(path.join("library.sqlite3"))?;
        std::fs::remove_dir(path)?;
        Ok(())
    }
    #[test]
    fn offline_lists_and_metadata() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "ember-offline-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let db = Store::open(&path)?;
        let dev = db.create_offline_list("DevVideos")?;
        let flight = db.create_offline_list("Flight")?;
        assert!(db.add_to_offline_list(dev, "Rust [aqz-KE-bpKQ].mp4")?);
        assert!(!db.add_to_offline_list(dev, "Rust [aqz-KE-bpKQ].mp4")?);
        assert!(db.add_to_offline_list(dev, "Systems [bbbbbbbbbbb].mp4")?);
        assert!(db.add_to_offline_list(flight, "Rust [aqz-KE-bpKQ].mp4")?);
        db.move_offline_list_item(dev, "Systems [bbbbbbbbbbb].mp4", -1)?;
        assert_eq!(
            db.offline_list_files(dev)?,
            ["Systems [bbbbbbbbbbb].mp4", "Rust [aqz-KE-bpKQ].mp4"]
        );
        db.add_to_offline_list(dev, "Third [ccccccccccc].mp4")?;
        db.reorder_offline_list_item(dev, "Third [ccccccccccc].mp4", 0)?;
        assert_eq!(
            db.offline_list_files(dev)?,
            [
                "Third [ccccccccccc].mp4",
                "Systems [bbbbbbbbbbb].mp4",
                "Rust [aqz-KE-bpKQ].mp4",
            ]
        );
        db.delete_offline_file("Third [ccccccccccc].mp4")?;
        assert_eq!(
            db.offline_list_files(dev)?,
            ["Systems [bbbbbbbbbbb].mp4", "Rust [aqz-KE-bpKQ].mp4"]
        );
        db.rename_offline_list(dev, "Dev Talks")?;
        assert_eq!(
            db.offline_lists()?,
            vec![(dev, "Dev Talks".into()), (flight, "Flight".into())]
        );
        db.reorder_offline_list(flight, 0)?;
        assert_eq!(
            db.offline_lists()?,
            vec![(flight, "Flight".into()), (dev, "Dev Talks".into())]
        );
        let meta = OfflineMeta {
            file: "Rust [aqz-KE-bpKQ].mp4".into(),
            video_id: "aqz-KE-bpKQ".into(),
            title: "Rust Talk".into(),
            channel: "Rust".into(),
            duration: "10:00".into(),
            thumb_path: "C:/tmp/aqz-KE-bpKQ.jpg".into(),
            sub_en: "C:/tmp/aqz-KE-bpKQ.en.vtt".into(),
            sub_en_auto: false,
            sub_tr: "C:/tmp/aqz-KE-bpKQ.tr.auto.vtt".into(),
            sub_tr_auto: true,
        };
        db.save_offline_meta(&meta)?;
        assert_eq!(db.offline_meta_for(&meta.file), Some(meta));
        db.delete_offline_list(dev)?;
        assert_eq!(db.offline_lists()?, vec![(flight, "Flight".into())]);
        assert_eq!(db.offline_list_files(flight)?, ["Rust [aqz-KE-bpKQ].mp4"]);
        db.record_usage_delta(crate::usage::UsageTotals {
            stream: 10_000,
            download: 50_000,
            browse: 2_500,
        })?;
        let snap = db.usage_snapshot();
        assert_eq!(snap.today.stream, 10_000);
        assert_eq!(snap.today.download, 50_000);
        assert_eq!(snap.today.browse, 2_500);
        assert_eq!(snap.all_time.total(), 62_500);
        db.reset_usage()?;
        assert_eq!(db.usage_snapshot().all_time.total(), 0);
        drop(db);
        std::fs::remove_file(path.join("library.sqlite3"))?;
        std::fs::remove_dir(path)?;
        Ok(())
    }
}

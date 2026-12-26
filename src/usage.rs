use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsageTotals {
    pub stream: u64,
    pub download: u64,
    pub browse: u64,
}

impl UsageTotals {
    pub fn total(self) -> u64 {
        self.stream
            .saturating_add(self.download)
            .saturating_add(self.browse)
    }
    pub fn is_zero(self) -> bool {
        self.stream == 0 && self.download == 0 && self.browse == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsageSnapshot {
    pub session: UsageTotals,
    pub today: UsageTotals,
    pub all_time: UsageTotals,
}

static SESSION_STREAM: AtomicU64 = AtomicU64::new(0);
static SESSION_DOWNLOAD: AtomicU64 = AtomicU64::new(0);
static SESSION_BROWSE: AtomicU64 = AtomicU64::new(0);

static PENDING_STREAM: AtomicU64 = AtomicU64::new(0);
static PENDING_DOWNLOAD: AtomicU64 = AtomicU64::new(0);
static PENDING_BROWSE: AtomicU64 = AtomicU64::new(0);

pub fn add_stream(bytes: u64) {
    if bytes > 0 {
        SESSION_STREAM.fetch_add(bytes, Relaxed);
        PENDING_STREAM.fetch_add(bytes, Relaxed);
    }
}

pub fn add_download(bytes: u64) {
    if bytes > 0 {
        SESSION_DOWNLOAD.fetch_add(bytes, Relaxed);
        PENDING_DOWNLOAD.fetch_add(bytes, Relaxed);
    }
}

pub fn add_browse(bytes: u64) {
    if bytes > 0 {
        SESSION_BROWSE.fetch_add(bytes, Relaxed);
        PENDING_BROWSE.fetch_add(bytes, Relaxed);
    }
}

pub fn session() -> UsageTotals {
    UsageTotals {
        stream: SESSION_STREAM.load(Relaxed),
        download: SESSION_DOWNLOAD.load(Relaxed),
        browse: SESSION_BROWSE.load(Relaxed),
    }
}

pub fn take_pending() -> UsageTotals {
    UsageTotals {
        stream: PENDING_STREAM.swap(0, Relaxed),
        download: PENDING_DOWNLOAD.swap(0, Relaxed),
        browse: PENDING_BROWSE.swap(0, Relaxed),
    }
}

pub fn reset_session() {
    SESSION_STREAM.store(0, Relaxed);
    SESSION_DOWNLOAD.store(0, Relaxed);
    SESSION_BROWSE.store(0, Relaxed);
    PENDING_STREAM.store(0, Relaxed);
    PENDING_DOWNLOAD.store(0, Relaxed);
    PENDING_BROWSE.store(0, Relaxed);
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = 1024. * 1024.;
    const GB: f64 = 1024. * 1024. * 1024.;
    const TB: f64 = 1024. * 1024. * 1024. * 1024.;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else if b < TB {
        format!("{:.2} GB", b / GB)
    } else {
        format!("{:.2} TB", b / TB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_byte_units_cleanly() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(12 * 1024 * 1024), "12.0 MB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024 / 2), "1.50 GB");
    }
}

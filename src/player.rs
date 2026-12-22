use crate::api::Streams;
use anyhow::{Context, Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use eframe::egui::{self, ColorImage};
use ff::{codec, format, frame, media::Type, software};
use ffmpeg_next as ff;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

struct State {
    video_horizon: f64,
    speed: f64,
    phase: f64,
    samples: VecDeque<(f32, f32)>,
    clock: f64,
    volume: f32,
    paused: bool,
    ready: bool,
    finished: bool,
    frame: Option<ColorImage>,
    error: Option<String>,
    duration: f64,
}
struct Shared {
    state: Mutex<State>,
    clock_tick: std::sync::Condvar,
    read_failed: AtomicBool,
    video_hidden: AtomicBool,
    stop: AtomicBool,
    ctx: egui::Context,
}
impl Shared {
    fn fail(&self, e: String) {
        if !self.stop.swap(true, Relaxed) {
            self.state.lock().unwrap().error = Some(e);
            self.ctx.request_repaint()
        }
    }
}
pub struct Player(Arc<Shared>);
impl Drop for Player {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        self.0.clock_tick.notify_all()
    }
}
impl Player {
    pub fn start(
        ctx: &egui::Context,
        streams: Streams,
        position: f64,
        volume: f32,
        paused: bool,
        duration: f64,
    ) -> Self {
        let shared = Arc::new(Shared {
            read_failed: AtomicBool::new(false),
            video_hidden: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            clock_tick: std::sync::Condvar::new(),
            ctx: ctx.clone(),
            state: Mutex::new(State {
                video_horizon: position,
                speed: 1.,
                phase: 0.,
                samples: VecDeque::with_capacity(8192),
                clock: position,
                volume,
                paused,
                frame: None,
                ready: false,
                finished: false,
                error: None,
                duration,
            }),
        });
        let local = streams.quality == "local";
        let resolved = streams.quality == "yt-dlp" || local;
        for kind in [Type::Audio, Type::Video] {
            let sh = shared.clone();
            let url = if kind == Type::Video {
                streams.video.clone()
            } else {
                streams
                    .audio
                    .clone()
                    .unwrap_or_else(|| streams.video.clone())
            };
            thread::spawn(move || {
                if let Err(e) = decode(&sh, &url, kind, position, resolved, local) {
                    sh.fail(format!("{kind:?} · {e:#}"))
                }
            });
        }
        Self(shared)
    }
    pub fn read_failed(&self) -> bool {
        self.0.read_failed.load(Relaxed)
    }
    pub fn set_video_hidden(&self, hidden: bool) {
        let prev = self.0.video_hidden.swap(hidden, Relaxed);
        if prev && !hidden {
            self.0.clock_tick.notify_all();
        }
    }
    #[cfg(test)]
    pub fn poll(
        &self,
        paused: bool,
        volume: f32,
    ) -> (f64, f64, Option<ColorImage>, Option<String>, bool) {
        self.poll_speed(paused, volume, 1.)
    }
    pub fn poll_speed(
        &self,
        paused: bool,
        volume: f32,
        speed: f64,
    ) -> (f64, f64, Option<ColorImage>, Option<String>, bool) {
        let mut st = self.0.state.lock().unwrap();
        st.paused = paused;
        st.volume = volume;
        st.speed = speed.clamp(0.5, 2.);
        (
            st.clock,
            st.duration,
            st.frame.take(),
            st.error.take(),
            st.finished,
        )
    }
}
fn nap() {
    thread::sleep(Duration::from_millis(3))
}
// The convenience iterator treats terminal network errors as EOF. Surface
// those errors so a failed download doesn't mark a video as fully watched.
fn read_packet(input: &mut format::context::Input, index: usize) -> Result<Option<ff::Packet>> {
    loop {
        let mut packet = ff::Packet::empty();
        match packet.read(input) {
            // A failed HTTP range can leave a truncated packet ahead of the
            // actual I/O error. Don't pass it to the decoder as a valid frame.
            Ok(()) if packet.stream() == index && packet.is_corrupt() => {
                anyhow::bail!("reading stream: damaged media packet")
            }
            Ok(()) if packet.stream() == index => return Ok(Some(packet)),
            Ok(()) | Err(ff::Error::InvalidData) => continue,
            Err(ff::Error::Eof) => return Ok(None),
            Err(e) => return Err(e).context("reading stream"),
        }
    }
}

// Read compressed packets ahead of presentation so network range requests
// don't block the next display deadline. Only one RGB frame is retained.
struct Packets {
    rx: std::sync::mpsc::Receiver<Result<Option<ff::Packet>>>,
    bytes: Arc<AtomicUsize>,
}
impl Packets {
    fn next(&self) -> Result<Option<ff::Packet>> {
        let packet = self.rx.recv().context("reading stream: reader stopped")??;
        if let Some(ref p) = packet {
            self.bytes.fetch_sub(p.size(), Relaxed);
        }
        Ok(packet)
    }
}
fn prefetch(
    mut input: format::context::Input,
    index: usize,
    sh: &Arc<Shared>,
    kind: Type,
    resolved: bool,
) -> Packets {
    // Give streams ample compressed headroom so HTTP range round-trips and
    // brief internet hiccups don't stall playback for several seconds.
    let (count, budget) = match (kind, resolved) {
        (Type::Video, false) => (1200, 12 * 1024 * 1024),
        (Type::Video, true) => (900, 10 * 1024 * 1024),
        _ => (900, 1024 * 1024),
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(count);
    let bytes = Arc::new(AtomicUsize::new(0));
    let queued = bytes.clone();
    let shared = sh.clone();
    thread::spawn(move || {
        while !shared.stop.load(Relaxed) {
            while queued.load(Relaxed) >= budget {
                if shared.stop.load(Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(15));
            }
            let packet = read_packet(&mut input, index);
            match &packet {
                Ok(Some(p)) => {
                    queued.fetch_add(p.size(), Relaxed);
                }
                Err(_) => {
                    shared.read_failed.store(true, Relaxed);
                    shared.ctx.request_repaint();
                }
                _ => {}
            }
            let end = !matches!(&packet, Ok(Some(_)));
            if tx.send(packet).is_err() || end {
                break;
            }
        }
    });
    Packets { rx, bytes }
}
struct AudioOut {
    _stream: cpal::Stream,
    device_name: String,
    rate: u32,
}
fn default_audio_name() -> Option<String> {
    cpal::default_host()
        .default_output_device()
        .and_then(|d| d.name().ok())
}
fn open_audio_output(sh: &Arc<Shared>, device_failed: &Arc<AtomicBool>) -> Result<AudioOut> {
    let device = cpal::default_host()
        .default_output_device()
        .context("no audio output")?;
    let device_name = device.name().unwrap_or_default();
    let default = device.default_output_config()?;
    let config = cpal::StreamConfig {
        channels: 2,
        sample_rate: default.sample_rate(),
        buffer_size: cpal::BufferSize::Default,
    };
    let rate = config.sample_rate.0.max(8000);
    let shared = sh.clone();
    let failed = device_failed.clone();
    let stream = device.build_output_stream(
        &config,
        move |data: &mut [f32], _| {
            data.fill(0.);
            if shared.stop.load(Relaxed) {
                return;
            }
            let Ok(mut st) = shared.state.try_lock() else {
                return;
            };
            // Don't run away from a stalled video connection. Resume once
            // the decoder has seen more timestamps, including sparse frames.
            if st.paused || !st.ready || st.clock > st.video_horizon + 0.15 {
                return;
            }
            for pair in data.as_chunks_mut::<2>().0 {
                let Some(&(l, r)) = st.samples.front() else {
                    break;
                };
                let (a, b) = st.samples.get(1).copied().unwrap_or((l, r));
                pair[0] = (l + (a - l) * st.phase as f32) * st.volume;
                pair[1] = (r + (b - r) * st.phase as f32) * st.volume;
                let speed = st.speed;
                st.phase += speed;
                while st.phase >= 1. {
                    st.samples.pop_front();
                    st.phase -= 1.;
                }
                st.clock += speed / rate as f64;
            }
            drop(st);
            shared.clock_tick.notify_one();
        },
        move |_| failed.store(true, Relaxed),
        None,
    )?;
    stream.play()?;
    Ok(AudioOut {
        _stream: stream,
        device_name,
        rate,
    })
}
fn decode(
    sh: &Arc<Shared>,
    url: &str,
    kind: Type,
    start: f64,
    resolved: bool,
    local: bool,
) -> Result<()> {
    ff::init()?;
    let weak = Arc::downgrade(sh);
    let make_opts = || {
        let mut opts = ff::Dictionary::new();
        // Media servers can reject open-ended byte ranges. Keep requests bounded
        // and allow automatic reconnect on brief network drops.
        opts.set(
            "request_size",
            if kind == Type::Video {
                "1048576"
            } else {
                "262144"
            },
        );
        opts.set("initial_request_size", "262144");
        opts.set("multiple_requests", "1");
        opts.set("rw_timeout", "12000000");
        if local {
            opts.set("protocol_whitelist", "file");
            opts.set("format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2");
        } else {
            opts.set("protocol_whitelist", "https,tls,tcp,crypto");
            opts.set("reconnect", "1");
            opts.set("reconnect_streamed", "1");
            opts.set("reconnect_delay_max", "2");
        }
        opts
    };
    let mut input = {
        let mut last = None;
        let max_tries = if resolved && !local { 2 } else { 1 };
        let mut opened = None;
        for attempt in 0..max_tries {
            let w = weak.clone();
            match format::input_with_interrupt_and_dictionary(
                url,
                move || w.upgrade().is_none_or(|s| s.stop.load(Relaxed)),
                make_opts(),
            ) {
                Ok(i) => {
                    opened = Some(i);
                    break;
                }
                Err(e) => {
                    last = Some(e);
                    if attempt + 1 < max_tries && !sh.stop.load(Relaxed) {
                        thread::sleep(Duration::from_millis(800));
                    }
                }
            }
        }
        match opened {
            Some(i) => i,
            None => return Err(last.unwrap()).context("opening media"),
        }
    };
    let stream = input.streams().best(kind).context("missing stream")?;
    let index = stream.index();
    let tb = f64::from(stream.time_base());
    let origin = if stream.start_time() == ff::ffi::AV_NOPTS_VALUE {
        0.
    } else {
        stream.start_time() as f64 * tb
    };
    let len = input.duration() as f64 / 1e6;
    if len > 0. {
        let mut st = sh.state.lock().unwrap();
        st.duration = if st.duration > 0. {
            st.duration.min(len)
        } else {
            len
        }
    }
    let mut context = codec::context::Context::from_parameters(stream.parameters())?;
    if kind == Type::Video {
        context.set_threading(codec::threading::Config::count(3));
    }
    let decoder = context.decoder();
    if start > 0. {
        input
            .seek(((start + origin) * 1e6) as i64, ..)
            .context("reading stream: seek")?
    }
    let packets = prefetch(input, index, sh, kind, resolved);
    if kind == Type::Audio {
        let mut dec = decoder.audio()?;
        let dec_format = dec.format();
        let dec_rate = dec.rate();
        let layout = if dec.channel_layout().is_empty() {
            ff::ChannelLayout::default(dec.channels() as i32)
        } else {
            dec.channel_layout()
        };
        let sample = ff::format::Sample::F32(ff::format::sample::Type::Packed);
        let device_failed = Arc::new(AtomicBool::new(false));
        let mut audio_out = Some(open_audio_output(sh, &device_failed)?);
        let mut rate = audio_out.as_ref().unwrap().rate;
        let mut resample = software::resampling::Context::get(
            dec_format,
            layout,
            dec_rate,
            sample,
            ff::ChannelLayout::STEREO,
            rate,
        )?;
        let mut last_device_check = Instant::now();
        let check_device = |audio_out: &mut Option<AudioOut>,
                            rate: &mut u32,
                            resample: &mut software::resampling::Context,
                            last_check: &mut Instant| {
            let failed = device_failed.load(Relaxed);
            if !failed && last_check.elapsed() < Duration::from_millis(650) {
                return;
            }
            *last_check = Instant::now();
            let want = default_audio_name();
            let cur = audio_out.as_ref().map(|o| o.device_name.as_str());
            if !failed && want.as_deref() == cur {
                return;
            }
            // Drop the previous WASAPI stream before opening the new default device
            // (e.g. Bluetooth earbuds connecting or disconnecting mid-playback).
            *audio_out = None;
            device_failed.store(false, Relaxed);
            match open_audio_output(sh, &device_failed) {
                Ok(new_out) => {
                    if new_out.rate != *rate {
                        if let Ok(new_resample) = software::resampling::Context::get(
                            dec_format,
                            layout,
                            dec_rate,
                            sample,
                            ff::ChannelLayout::STEREO,
                            new_out.rate,
                        ) {
                            *rate = new_out.rate;
                            *resample = new_resample;
                            let mut st = sh.state.lock().unwrap();
                            st.samples.clear();
                            st.phase = 0.;
                        }
                    }
                    *audio_out = Some(new_out);
                }
                Err(_) => {
                    device_failed.store(true, Relaxed);
                }
            }
        };
        let mut frame = frame::Audio::empty();
        let mut first = true;
        loop {
            if sh.stop.load(Relaxed) {
                return Ok(());
            }
            check_device(
                &mut audio_out,
                &mut rate,
                &mut resample,
                &mut last_device_check,
            );
            let packet = packets.next()?;
            if let Some(p) = &packet {
                dec.send_packet(p).context("reading stream: audio packet")?
            } else {
                dec.send_eof()?
            }
            while dec.receive_frame(&mut frame).is_ok() {
                check_device(
                    &mut audio_out,
                    &mut rate,
                    &mut resample,
                    &mut last_device_check,
                );
                let raw_pts = frame.timestamp().map(|t| t as f64 * tb - origin);
                let pts = raw_pts.unwrap_or(start);
                if frame.channel_layout().is_empty() {
                    frame.set_channel_layout(layout)
                }
                let count = (frame.samples() * rate as usize / dec_rate as usize) + 256;
                let mut converted = frame::Audio::new(sample, count, ff::ChannelLayout::STEREO);
                resample.run(&frame, &mut converted)?;
                let skip = ((start - pts).max(0.) * rate as f64).round() as usize;
                if skip >= converted.samples() {
                    continue;
                }
                let samples = &converted.plane::<(f32, f32)>(0)[skip..];
                let samples_rate = rate;
                let frame_start_pts = raw_pts.map(|p| p + skip as f64 / samples_rate as f64);
                loop {
                    if sh.stop.load(Relaxed) {
                        return Ok(());
                    }
                    check_device(
                        &mut audio_out,
                        &mut rate,
                        &mut resample,
                        &mut last_device_check,
                    );
                    if rate != samples_rate {
                        break;
                    }
                    {
                        let mut st = sh.state.lock().unwrap();
                        if st.samples.len() < rate as usize / 2 {
                            if first {
                                st.clock = pts.max(start);
                                first = false
                            } else if let Some(stream_pts) = frame_start_pts {
                                // Prevent long-video clock drift (e.g. after 40+ min or BT device swaps).
                                let buffered = st.samples.len() as f64 / rate as f64;
                                let expected = stream_pts - buffered;
                                let drift = expected - st.clock;
                                if drift.abs() > 0.25 {
                                    st.clock = expected;
                                } else if drift.abs() > 0.045 {
                                    st.clock += drift * 0.25;
                                }
                            }
                            st.samples.extend(samples);
                            break;
                        }
                    }
                    nap()
                }
            }
            if packet.is_none() {
                break;
            }
        }
        ensure!(!first, "no audio samples");
        while !sh.stop.load(Relaxed) && !sh.state.lock().unwrap().samples.is_empty() {
            check_device(
                &mut audio_out,
                &mut rate,
                &mut resample,
                &mut last_device_check,
            );
            nap()
        }
        let mut st = sh.state.lock().unwrap();
        ensure!(
            st.duration <= 0. || st.clock + 2. >= st.duration,
            "reading stream: premature audio end"
        );
        st.finished = true;
        drop(st);
        sh.ctx.request_repaint();
    } else {
        let mut dec = decoder.video()?;
        // Incomplete HTTP probes can leave the decoder format unspecified.
        // libswscale can abort on that value, so use the first decoded frame.
        let mut scale = None;
        let mut frame = frame::Video::empty();
        let mut rgb = frame::Video::empty();
        let mut first = true;
        let mut dropped: u8 = 0;
        loop {
            if sh.stop.load(Relaxed) {
                return Ok(());
            }
            let packet = packets.next()?;
            if let Some(p) = &packet {
                dec.send_packet(p).context("reading stream: video packet")?
            } else {
                dec.send_eof()?
            }
            while dec.receive_frame(&mut frame).is_ok() {
                let pts = frame
                    .timestamp()
                    .map(|t| t as f64 * tb - origin)
                    .unwrap_or(start);
                if pts + 0.04 < start {
                    continue;
                }
                let clock = {
                    let mut state = sh.state.lock().unwrap();
                    state.video_horizon = state.video_horizon.max(pts);
                    if sh.video_hidden.load(Relaxed) {
                        state.ready = true;
                    }
                    state.clock
                };
                if sh.video_hidden.load(Relaxed) {
                    // Audio-only background tab mode: pace decoded timestamps against
                    // the audio clock and skip expensive swscale/RGBA frame conversion.
                    let mut st = sh.state.lock().unwrap();
                    while sh.video_hidden.load(Relaxed)
                        && (st.paused || pts > st.clock + 0.05)
                        && !st.finished
                        && !sh.stop.load(Relaxed)
                    {
                        st = sh
                            .clock_tick
                            .wait_timeout(st, Duration::from_millis(40))
                            .unwrap()
                            .0;
                    }
                    if st.finished || sh.stop.load(Relaxed) {
                        return Ok(());
                    }
                    if sh.video_hidden.load(Relaxed) {
                        first = false;
                        dropped = 0;
                        continue;
                    }
                }
                // Convert before the deadline, then present against the audio clock.
                if !first && dropped < 2 && pts + 0.09 < clock {
                    dropped += 1;
                    continue;
                }
                let (w, h) = (frame.width(), frame.height());
                ensure!(
                    w > 0
                        && h > 0
                        && w <= 8192
                        && h <= 8192
                        && frame.format() != format::Pixel::None,
                    "reading stream: invalid decoded video frame"
                );
                let scaler = match &mut scale {
                    Some(scaler) => scaler,
                    None => scale.insert(software::scaling::context::Context::get(
                        frame.format(),
                        w,
                        h,
                        format::Pixel::RGBA,
                        w,
                        h,
                        software::scaling::flag::Flags::BILINEAR,
                    )?),
                };
                scaler.run(&frame, &mut rgb)?;
                let row_bytes = w as usize * 4;
                let stride = rgb.stride(0);
                // Finish the upload buffer before its deadline. Wake on actual
                // audio progress instead of polling with the Windows sleep timer.
                let next = if stride == row_bytes && rgb.data(0).len() >= row_bytes * h as usize {
                    ColorImage::from_rgba_unmultiplied(
                        [w as _, h as _],
                        &rgb.data(0)[..row_bytes * h as usize],
                    )
                } else {
                    let mut rgba = Vec::with_capacity(row_bytes * h as usize);
                    for row in rgb.data(0).chunks(stride).take(h as usize) {
                        rgba.extend_from_slice(&row[..row_bytes]);
                    }
                    ColorImage::from_rgba_unmultiplied([w as _, h as _], &rgba)
                };
                let mut st = sh.state.lock().unwrap();
                while !first
                    && (st.paused || pts > st.clock + 0.005)
                    && !st.finished
                    && !sh.stop.load(Relaxed)
                {
                    st = sh
                        .clock_tick
                        .wait_timeout(st, Duration::from_millis(40))
                        .unwrap()
                        .0;
                }
                if st.finished || sh.stop.load(Relaxed) {
                    return Ok(());
                }
                if !first && dropped < 2 && pts + 0.08 < st.clock {
                    dropped += 1;
                    continue;
                }
                if first && !st.ready && st.clock > pts + 0.05 {
                    st.clock = pts;
                }
                let stale = st.frame.replace(next);
                st.ready = true;
                drop(st);
                drop(stale);
                first = false;
                dropped = 0;
                sh.ctx.request_repaint();
            }
            if packet.is_none() {
                break;
            }
        }
        ensure!(!first, "no video frames");
        let mut st = sh.state.lock().unwrap();
        ensure!(
            st.duration <= 0. || st.video_horizon + 2. >= st.duration,
            "reading stream: premature video end"
        );
        st.video_horizon = f64::INFINITY;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "uses YouTube and the default WASAPI device at zero volume"]
    fn live_playback() -> Result<()> {
        let data = crate::api::watch("aqz-KE-bpKQ", 720, "Auto", None, true, "original")?;
        let mut streams = data.streams.context(data.error)?;
        let ctx = egui::Context::default();
        for pos in [0., 42.] {
            if pos > 0. {
                ensure!(streams.select(360), "missing lower resolution");
                ensure!(streams.height <= 360);
            }
            println!("playing {}p", streams.height);
            let p = Player::start(&ctx, streams.clone(), pos, 0., false, data.duration);
            let begin = std::time::Instant::now();
            let mut frames = 0;
            loop {
                let (t, _, im, err, done) = p.poll(false, 0.);
                if let Some(e) = err {
                    anyhow::bail!("{e}")
                }
                ensure!(
                    !done && begin.elapsed().as_secs() < 30,
                    "timeout at {t} with {frames} frames"
                );
                if im.is_some() {
                    frames += 1
                }
                if t > pos + 3. && frames > 3 {
                    println!("received {frames} frames at {t:.3}");
                    let time = p.poll(true, 0.).0;
                    thread::sleep(Duration::from_millis(150));
                    assert_eq!(p.poll(true, 0.).0, time);
                    break;
                }
                nap()
            }
        }
        Ok(())
    }
    #[test]
    #[ignore = "uses the bundled resolver and the default audio device at zero volume"]
    fn resolved_seek() -> Result<()> {
        let mut streams = crate::api::fallback("aqz-KE-bpKQ", 1080, "original")?;
        println!("resolver returned {} resolutions", streams.choices.len());
        ensure!(streams.select(720), "resolver quality switch failed");
        let player = Player::start(&egui::Context::default(), streams, 300., 0., false, 635.);
        let begin = std::time::Instant::now();
        let mut frames = 0;
        loop {
            let (t, _, im, err, done) = player.poll(false, 0.);
            if let Some(e) = err {
                anyhow::bail!("{e}")
            }
            if im.is_some() {
                frames += 1
            }
            if t >= 303. && frames > 5 {
                println!("resolved seek: {frames} frames at {t:.3}");
                return Ok(());
            }
            ensure!(!done && begin.elapsed().as_secs() < 45, "timeout at {t}");
            nap()
        }
    }
}

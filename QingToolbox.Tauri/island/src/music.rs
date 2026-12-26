/// Reserve expansion room before choosing a side, so hovering cannot
/// move the capsule out from under the pointer.
pub fn dock(
    mut b: crate::overlay::Bounds,
    main: crate::overlay::Bounds,
    badge: crate::overlay::Bounds,
    m: &crate::display::MonitorMetrics,
    s: &crate::settings::Settings,
) -> crate::overlay::Bounds {
    let gap = m.to_physical(9. * s.scale);
    let mut left = main.x;
    let mut right = main.x + main.width;
    if !badge.is_empty() {
        left = left.min(badge.x);
        right = right.max(badge.x + badge.width);
    }
    let space_left = left - m.x - gap;
    let space_right = m.x + m.width as i32 - right - gap;
    let room = m.to_physical(380. * s.scale).min(m.width as i32);
    let below = s.anchor.grows_downward();
    b.y = if below {
        main.y
    } else {
        main.y + main.height - b.height
    };
    if space_left >= room {
        b.x = left - gap - b.width;
    } else if space_right >= room {
        b.x = right + gap;
    } else {
        b.x = main.x + (main.width - b.width) / 2;
        let top = main.y.min(if badge.is_empty() { main.y } else { badge.y });
        let bottom = (main.y + main.height).max(badge.y + badge.height);
        let fits = bottom + gap + m.to_physical(188. * s.scale) <= m.y + m.height as i32;
        b.y = if fits && below || top - m.y < gap + m.to_physical(188. * s.scale) {
            bottom + gap
        } else {
            top - gap - b.height
        };
    }
    b.x = b.x.clamp(m.x, (m.x + m.width as i32 - b.width).max(m.x));
    b.y = b.y.clamp(m.y, (m.y + m.height as i32 - b.height).max(m.y));
    b
}

pub fn step() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_millis() / 42) as u64
}

pub fn fade(start: Instant, entering: bool, now: Instant) -> u8 {
    let p=(now.saturating_duration_since(start).as_secs_f64()/if entering {0.28} else {0.22}).min(1.);
    let eased=p*p*(3.-2.*p);
    ((if entering {eased} else {1.-eased})*255.).round() as u8
}
#[test]
fn fade_is_bounded_and_reversible() {
    let start=Instant::now();
    assert_eq!(fade(start,true,start),0);
    assert_eq!(fade(start,false,start),255);
    assert_eq!(fade(start,true,start+Duration::from_millis(140)),128);
    assert_eq!(fade(start,false,start+Duration::from_millis(220)),0);
}
#[test]
fn keeps_music_clear_of_both_islands() {
    use crate::{display::MonitorMetrics, overlay::Bounds, settings::Settings};
    for width in [800, 1280, 1920] {
        let m = MonitorMetrics {
            x: 0,
            y: 0,
            width,
            height: 900,
            scale: 1.,
            primary: true,
        };
        for x in [12, (width as i32 - 286) / 2, width as i32 - 298] {
            let main = Bounds {
                x,
                y: 12,
                width: 286,
                height: 32,
            };
            let badge = Bounds {
                x: if x + 358 < width as i32 {
                    x + 295
                } else {
                    x - 67
                },
                y: 12,
                width: 58,
                height: 32,
            };
            let mut center = None;
            for (w, h) in [(68, 32), (314, 132), (362, 178)] {
                let b = dock(
                    Bounds {
                        x: 0,
                        y: 0,
                        width: w,
                        height: h,
                    },
                    main,
                    badge,
                    &m,
                    &Settings::default(),
                );
                for other in [main, badge] {
                    assert!(
                        b.x + b.width <= other.x
                            || other.x + other.width <= b.x
                            || b.y >= other.y + other.height
                    );
                }
                let (a, c) = *center.get_or_insert((b.x + b.width / 2, b.y + b.height / 2));
                assert!(b.x <= a && b.x + b.width > a && b.y <= c && b.y + b.height > c);
            }
        }
    }
}

use std::{
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    core::Result,
    Graphics::Imaging::*,
    Media::{
        Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        },
        MediaPlaybackType,
    },
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub video: bool,
    pub app_label: &'static str,
    pub title: String,
    pub artist: String,
    pub source: String,
    pub playing: bool,
    pub duration: f64,
    pub position: f64,
    pub sampled: Instant,
    pub rate: f64,
    pub art: Arc<Vec<u8>>,
    pub tint: u32,
    pub controls: [bool; 3],
    pub seekable: bool,
}
impl Track {
    fn projected(&self, now: Instant) -> f64 {
        let elapsed = if self.playing { now.saturating_duration_since(self.sampled).as_secs_f64() } else { 0. };
        (self.position + elapsed * self.rate).clamp(0., self.duration.max(0.))
    }
    pub fn identity(&self) -> (String, String, String) {
        (self.source.clone(), self.title.clone(), self.artist.clone())
    }
    pub fn button(&self, w: f64, x: f64, y: f64) -> Option<usize> {
        if !(88.0..126.0).contains(&y) {
            return None;
        }
        (0..3).find(|i| (x - (w / 2. + (*i as f64 - 1.) * 54.)).abs() < 21.)
    }
}
pub enum Action {
    Button(usize),
    Seek(f64),
}
pub fn seek_at(w: f64, x: f64, y: f64) -> Option<f64> {
    (w > 118. && (68.0..87.0).contains(&y) && (59.0..=w - 59.).contains(&x))
        .then(|| (x - 59.) / (w - 118.))
}
#[derive(Default)]
struct Playback {
    track: Option<Track>,
    session: Option<Session>,
    // Keep seek and play intents independent: a pause can follow a seek.
    seek: Option<Instant>,
    toggle: Option<Instant>,
}

impl Playback {
    fn reconcile(&mut self, mut next: Track) {
        let now = next.sampled;
        if let Some(old) = self.track.as_ref().filter(|t| t.identity() == next.identity()) {
            let expected = old.projected(now);
            let delta = next.position - expected;
            let recent = |at: Instant| now.saturating_duration_since(at) < Duration::from_millis(1600);
            let wait_play = self.toggle.is_some_and(recent) && next.playing != old.playing;
            let wait_seek = self.seek.is_some_and(recent) && delta.abs() > 0.8;
            if wait_play {
                next.playing = old.playing;
                next.controls[1] = old.controls[1];
                next.rate = old.rate;
            } else {
                self.toggle = None;
            }
            if !wait_seek { self.seek = None; }
            // Ignore small negative clock corrections, but allow real rewinds,
            // including those performed directly in the browser.
            if wait_play || wait_seek || (old.playing && (-1.2..0.).contains(&delta)) {
                next.position = expected.min(next.duration.max(0.));
            }
        } else {
            self.toggle = None;
            self.seek = None;
        }
        self.track = Some(next);
    }
}

enum Command { Play(bool), Seek(i64), Previous, Next }
struct Request { session: Session, command: Command, at: Instant }

pub struct Player {
    pub modes: (bool, bool),
    latest: Arc<Mutex<Playback>>,
    tx: mpsc::SyncSender<Request>,
}
impl Player {
    pub fn snapshot(&self) -> Option<Track> {
        self.latest.lock().ok()?.track.clone()
    }
    pub fn control(&self, shown: &Track, action: Action) -> Option<Track> {
        let mut state = self.latest.lock().ok()?;
        let mut track = state.track.clone()?;
        if track.identity() != shown.identity() { return None; }
        let session = state.session.clone()?;
        let at = Instant::now();
        track.position = track.projected(at);
        track.sampled = at;
        let command = match action {
            Action::Button(i) if track.controls.get(i) == Some(&true) => match i {
                0 => Command::Previous,
                2 => Command::Next,
                _ => {
                    track.playing = !track.playing;
                    if track.playing && track.rate == 0. { track.rate = 1.; }
                    Command::Play(track.playing)
                }
            },
            Action::Seek(f) if track.seekable => {
                track.position = track.duration * f.clamp(0., 1.);
                Command::Seek((track.position * 1e7) as i64)
            }
            _ => return None,
        };
        self.tx.try_send(Request { session, command, at }).ok()?;
        match action {
            Action::Button(1) => state.toggle = Some(at),
            Action::Seek(_) => state.seek = Some(at),
            _ => {}
        }
        state.track = Some(track.clone());
        Some(track)
    }

    pub fn start(modes: (bool, bool)) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel::<Request>(12);
        let (wake, refresh) = mpsc::sync_channel(1);
        let latest = Arc::new(Mutex::new(Playback::default()));
        let shared = latest.clone();
        std::thread::Builder::new().name("Island media controls".into()).spawn(move || {
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() { return; }
            while let Ok(Request { session, command, at }) = rx.recv() {
                if at.elapsed() > Duration::from_millis(1500) { continue; }
                let op = match command {
                    Command::Play(true) => session.TryPlayAsync(),
                    Command::Play(false) => session.TryPauseAsync(),
                    Command::Previous => session.TrySkipPreviousAsync(),
                    Command::Next => session.TrySkipNextAsync(),
                    Command::Seek(pos) => session.TryChangePlaybackPositionAsync(pos),
                };
                let _ = op.and_then(|v| v.get());
                let _ = wake.try_send(());
            }
            unsafe { RoUninitialize() }
        }).ok()?;
        std::thread::Builder::new().name("Island media".into()).spawn(move || {
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() { return; }
            run(shared, refresh, modes);
            unsafe { RoUninitialize() }
        }).ok()?;
        Some(Self { latest, tx, modes })
    }
}
fn run(shared: Arc<Mutex<Playback>>, rx: mpsc::Receiver<()>, modes: (bool, bool)) {
    let mut manager = None;
    let mut played = Instant::now();
    let mut misses = 0;
    loop {
        if manager.is_none() { manager = Manager::RequestAsync().and_then(|v| v.get()).ok(); }
        let current = shared.lock().unwrap().track.clone();
        let started = Instant::now();
        let found = match manager.as_ref().map(|m| read(m, current.as_ref(), modes)) {
            Some(Ok(v)) => v,
            _ => { manager = None; None }
        };
        let delay = {
            let mut state = shared.lock().unwrap();
            // Never publish a sample that started before the latest click.
            if state.track.as_ref().is_some_and(|t| t.sampled > started) { continue; }
            if let Some((session, track)) = found {
                if track.playing || state.toggle.is_some() { played = Instant::now(); }
                if track.playing || played.elapsed() < Duration::from_secs(10) || state.toggle.is_some() {
                    state.session = Some(session);
                    state.reconcile(track);
                } else { *state = Playback::default(); }
                misses = 0;
            } else {
                misses += 1;
                if misses >= 2 { *state = Playback::default(); }
            }
            if state.toggle.is_some() || state.seek.is_some() { 100 }
            else if state.track.is_some() { 600 } else { 1800 }
        };
        if matches!(rx.recv_timeout(Duration::from_millis(delay)), Err(mpsc::RecvTimeoutError::Disconnected)) { break; }
    }
}
fn artwork(data: &Properties) -> Result<Vec<u8>> {
    let stream = data.Thumbnail()?.OpenReadAsync()?.get()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
    if decoder.PixelWidth()? > 8192 || decoder.PixelHeight()? > 8192 {
        return Ok(vec![]);
    }
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(96)?;
    transform.SetScaledHeight(96)?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .get()?
        .DetachPixelData()?;
    Ok(pixels.to_vec())
}
fn tint(pixels: &[u8]) -> u32 {
    let mut rgb = [0u64; 3];
    let mut total = 0;
    for p in pixels.chunks_exact(4) {
        let weight = (*p[..3].iter().max().unwrap() - *p[..3].iter().min().unwrap()) as u64;
        if weight > 22 && p[3] > 180 {
            total += weight;
            for j in 0..3 {
                rgb[j] += weight * p[j] as u64;
            }
        }
    }
    if total == 0 {
        return 0x68dfce;
    }
    rgb.into_iter()
        .fold(0, |v, c| v * 256 + (70 + c * 185 / (255 * total)) as u32)
}
fn source_label(app: &str, video: bool) -> (&'static str, bool) {
    for (key, label) in [("edge", "Microsoft Edge"), ("chrome", "Chrome"), ("firefox", "Firefox"),
                         ("brave", "Brave"), ("vivaldi", "Vivaldi"), ("bilibili", "哔哩哔哩")] {
        if app.contains(key) { return (label, true); }
    }
    if video { ("视频播放", true) } else if app.contains("cerumusic") { ("澜音", false) } else { ("系统媒体", false) }
}

fn read(m: &Manager, old: Option<&Track>, modes: (bool, bool)) -> Result<Option<(Session, Track)>> {
    let mut best = None;
    let mut score = 0;
    let sessions = m.GetSessions()?;
    for i in 0..sessions.Size()? {
        let Ok(s) = sessions.GetAt(i) else { continue };
        let Ok(info) = s.GetPlaybackInfo() else {
            continue;
        };
        let Ok(status) = info.PlaybackStatus() else {
            continue;
        };
        let playing = status == Status::Playing;
        if !playing && status != Status::Paused {
            continue;
        }
        let Ok(source) = s.SourceAppUserModelId() else { continue };
        let source = source.to_string();
        let app = source.to_ascii_lowercase();
        let (app_label, video) = source_label(&app,
            info.PlaybackType().and_then(|v| v.Value()).ok() == Some(MediaPlaybackType::Video));
        if !(if video { modes.1 } else { modes.0 }) { continue; }
        let Ok(data) = s.TryGetMediaPropertiesAsync().and_then(|v| v.get()) else {
            continue;
        };
        let title = data.Title().unwrap_or_default().to_string();
        let artist = data.Artist().unwrap_or_default().to_string();
        if title.trim().is_empty() {
            continue;
        }
        let prev = old.filter(|v| v.source == source && v.title == title && v.artist == artist);
        if !playing && prev.is_none() {
            continue;
        }
        let rank =
            1 + 4 * playing as u8 + 2 * video as u8 + prev.is_some() as u8;
        if rank <= score {
            continue;
        }
        score = rank;
        let (art, color) = if let Some(t) = prev {
            (t.art.clone(), t.tint)
        } else {
            let bytes = artwork(&data).unwrap_or_default();
            let color = tint(&bytes);
            (Arc::new(bytes), color)
        };
        let mut duration = 0.;
        let rate = info.PlaybackRate().and_then(|v| v.Value()).ok()
            .filter(|r| r.is_finite() && *r >= 0.).unwrap_or(1.);
        let mut position = 0.;
        if let Ok(t) = s.GetTimelineProperties() {
            duration = t.EndTime()?.Duration as f64 / 1e7;
            position = t.Position()?.Duration as f64 / 1e7;
            if playing {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64();
                let age = now - (t.LastUpdatedTime()?.UniversalTime as f64 / 1e7 - 11644473600.);
                if age > 0. && age <= duration {
                    position += age * rate;
                }
            }
            position = position.max(0.).min(duration.max(0.));
        }
        let c = info.Controls()?;
        best = Some((
            s,
            Track {
                video,
                app_label,
                source,
                title,
                artist,
                playing,
                art,
                tint: color,
                duration,
                position,
                sampled: Instant::now(),
                rate,
                seekable: duration > 0. && c.IsPlaybackPositionEnabled().unwrap_or(false),
                controls: [
                    c.IsPreviousEnabled()?,
                    if playing {
                        c.IsPauseEnabled()?
                    } else {
                        c.IsPlayEnabled()?
                    },
                    c.IsNextEnabled()?,
                ],
            },
        ));
    }
    Ok(best)
}
#[test]
fn media_sources() {
    assert_eq!(source_label("msedge.exe",false),("Microsoft Edge",true));
    assert!(source_label("player",true).1);
    assert!(!source_label("com.cerumusic.app",false).1);
}

#[cfg(test)]
mod playback_tests {
    use super::*;
    fn sample(sampled: Instant, position: f64, playing: bool) -> Track {
        Track {
            video: true, app_label: "Edge", title: "test".into(), source: "edge".into(),
            artist: String::new(), playing, duration: 300., position, sampled, rate: 1.,
            art: Default::default(), tint: 0, controls: [true; 3], seekable: true,
        }
    }
    #[test]
    fn stale_reports_do_not_reset_seek_or_pause() {
        let now = Instant::now();
        let mut state = Playback {
            track: Some(sample(now, 100., false)), toggle: Some(now), seek: Some(now),
            ..Playback::default()
        };
        state.reconcile(sample(now + Duration::from_millis(100), 15., true));
        assert_eq!(state.track.as_ref().unwrap().position, 100.);
        assert!(!state.track.as_ref().unwrap().playing);
        state.reconcile(sample(now + Duration::from_millis(300), 100., false));
        assert!(state.seek.is_none() && state.toggle.is_none());
    }
    #[test]
    fn small_clock_drift_is_smoothed_but_browser_rewind_wins() {
        let now = Instant::now();
        let mut state = Playback::default();
        state.reconcile(sample(now, 59.9, true));
        state.reconcile(sample(now + Duration::from_millis(300), 59.95, true));
        assert!(state.track.as_ref().unwrap().position >= 60.);
        state.reconcile(sample(now + Duration::from_secs(1), 5., true));
        assert_eq!(state.track.unwrap().position, 5.);
    }
    #[test]
    fn unacknowledged_actions_expire_and_new_media_clears_intents() {
        let now = Instant::now();
        let mut state = Playback {
            track: Some(sample(now, 100., true)), toggle: Some(now), seek: Some(now),
            ..Playback::default()
        };
        state.reconcile(sample(now + Duration::from_secs(2), 12., false));
        assert_eq!(state.track.as_ref().unwrap().position, 12.);
        assert!(!state.track.as_ref().unwrap().playing);
        state.seek = Some(now + Duration::from_secs(2));
        let mut next = sample(now + Duration::from_secs(2), 0., true);
        next.title = "next".into();
        state.reconcile(next);
        assert!(state.seek.is_none());
        assert_eq!(state.track.unwrap().position, 0.);
    }
}
#[test]
fn cover_colors() {
    assert_eq!(tint(&[]), 0x68dfce);
    assert_eq!(tint(&[255, 0, 0, 255]), 0xff4646)
}
#[test]
#[ignore = "reads current Windows media session"]
fn local_session() {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.unwrap();
    let m = Manager::RequestAsync().unwrap().get().unwrap();
    if let Some((_, t)) = read(&m, None, (true,true)).unwrap() {
        println!(
            "Playing={}, pixels={}, duration={}, position={},controls={:?}",
            t.playing,
            t.art.len(),
            t.duration,
            t.position,
            t.controls
        )
    } else {
        println!("No music")
    }
}

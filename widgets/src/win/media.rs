//! Now playing via Windows.Media.Control (GlobalSystemMediaTransportControlsSessionManager,
//! Windows 10 1809+). Entirely event driven: WinRT events arrive on thread-pool threads, which
//! update a shared MediaInfo and PostMessage the UI thread. No polling.
//! If the API is missing (older Windows) the media widget hides itself.
//! v0.5: started lazily (only when a Now Playing widget exists); also reads the album art
//! thumbnail (decoded once per track, max 512 px) and the timeline for the progress bar.

use crate::model::MediaInfo;
use crate::{wlog, wlog_once};
use std::sync::Mutex;
use windows::Foundation::{AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation, TypedEventHandler};
use windows::Media::Control::*;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

struct State {
    mgr: Option<GlobalSystemMediaTransportControlsSessionManager>,
    session: Option<GlobalSystemMediaTransportControlsSession>,
    tokens: Vec<(u8, EventRegistrationToken)>,
    hwnd: isize,
    msg: u32,
    started: bool,
}

static STATE: Mutex<State> = Mutex::new(State { mgr: None, session: None, tokens: Vec::new(), hwnd: 0, msg: 0, started: false });
pub static INFO: Mutex<MediaInfo> = Mutex::new(MediaInfo {
    available: false,
    has_session: false,
    title: String::new(),
    artist: String::new(),
    album: String::new(),
    playing: false,
    app: String::new(),
    art_id: 0,
    has_art: false,
    pos_s: 0.0,
    dur_s: 0.0,
});
/// Decoded album art of the current track (straight RGBA) and its id.
pub static ART: Mutex<Option<(u32, crate::glass::Image)>> = Mutex::new(None);
static ART_KEY: Mutex<String> = Mutex::new(String::new());
static ART_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Timeline: (position s, duration s, when the position was read).
pub static TIMELINE: Mutex<Option<(f32, f32, std::time::Instant)>> = Mutex::new(None);

fn read_art(p: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<crate::glass::Image> {
    use windows::Storage::Streams::{DataReader, IInputStream};
    use windows::core::Interface;
    let r = p.Thumbnail().ok()?;
    let st = r.OpenReadAsync().ok()?.get().ok()?;
    let size = st.Size().ok()? as u32;
    if size == 0 || size > 16 << 20 {
        return None;
    }
    let input: IInputStream = st.cast().ok()?;
    let rd = DataReader::CreateDataReader(&input).ok()?;
    rd.LoadAsync(size).ok()?.get().ok()?;
    let mut buf = vec![0u8; size as usize];
    rd.ReadBytes(&mut buf).ok()?;
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory =
            windows::Win32::System::Com::CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).ok()?;
        super::wallpaper::decode_bytes(&wic, &buf, 512)
    }
}

fn notify() {
    let (h, m) = {
        let s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        (s.hwnd, s.msg)
    };
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), m, WPARAM(0), LPARAM(0));
        }
    }
}

fn friendly_app(aumid: &str) -> String {
    let a = aumid.to_ascii_lowercase();
    for (k, v) in [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("zunemusic", "Groove Music"),
        ("zunevideo", "Films & TV"),
        ("vlc", "VLC"),
        ("foobar", "foobar2000"),
        ("music.ui", "Media Player"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("tidal", "TIDAL"),
        ("deezer", "Deezer"),
    ] {
        if a.contains(k) {
            return v.to_string();
        }
    }
    let base = aumid.rsplit(['\\', '!']).next().unwrap_or(aumid);
    base.trim_end_matches(".exe").to_string()
}

/// Reads the current session's state. Runs on a thread-pool thread (blocking .get() is fine).
fn refresh() {
    let session = { STATE.lock().unwrap_or_else(|e| e.into_inner()).session.clone() };
    let mut info = MediaInfo { available: true, ..Default::default() };
    if let Some(s) = session {
        info.has_session = true;
        if let Ok(pi) = s.GetPlaybackInfo() {
            if let Ok(st) = pi.PlaybackStatus() {
                info.playing = st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
            }
        }
        if let Ok(a) = s.SourceAppUserModelId() {
            info.app = friendly_app(&a.to_string_lossy());
        }
        match s.TryGetMediaPropertiesAsync().and_then(|op| op.get()) {
            Ok(p) => {
                info.title = p.Title().map(|t| t.to_string_lossy()).unwrap_or_default();
                info.artist = p.Artist().map(|t| t.to_string_lossy()).unwrap_or_default();
                info.album = p.AlbumTitle().map(|t| t.to_string_lossy()).unwrap_or_default();
                if info.artist.is_empty() {
                    info.artist = p.AlbumArtist().map(|t| t.to_string_lossy()).unwrap_or_default();
                }
                // Album art: decoded once per track.
                let key = format!("{}|{}|{}|{}", info.app, info.title, info.artist, info.album);
                let fresh = { *ART_KEY.lock().unwrap_or_else(|e| e.into_inner()) != key };
                if fresh {
                    *ART_KEY.lock().unwrap_or_else(|e| e.into_inner()) = key;
                    let art = read_art(&p);
                    let mut g = ART.lock().unwrap_or_else(|e| e.into_inner());
                    *g = art.map(|a| (ART_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, a));
                    if g.is_some() {
                        wlog_once!("media_art", "media: first album art decoded");
                    }
                }
                if let Some((id, _)) = ART.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    info.art_id = *id;
                    info.has_art = true;
                }
            }
            Err(e) => wlog_once!("media_props", "media: TryGetMediaPropertiesAsync failed: {e}"),
        }
        if let Ok(tl) = s.GetTimelineProperties() {
            let pos = tl.Position().map(|t| t.Duration as f32 / 1e7).unwrap_or(0.0);
            let start = tl.StartTime().map(|t| t.Duration as f32 / 1e7).unwrap_or(0.0);
            let end = tl.EndTime().map(|t| t.Duration as f32 / 1e7).unwrap_or(0.0);
            let dur = (end - start).max(0.0);
            *TIMELINE.lock().unwrap_or_else(|e| e.into_inner()) = if dur > 1.0 { Some((pos - start, dur, std::time::Instant::now())) } else { None };
            info.dur_s = dur;
        }
    } else {
        *ART.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *ART_KEY.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
        *TIMELINE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    let changed = {
        let mut g = INFO.lock().unwrap_or_else(|e| e.into_inner());
        let ch = *g != info;
        *g = info;
        ch
    };
    if changed {
        notify();
    }
}

fn bind_session() {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    // drop old handlers
    if let Some(old) = st.session.take() {
        for (kind, tok) in st.tokens.drain(..) {
            let _ = match kind {
                0 => old.RemoveMediaPropertiesChanged(tok),
                1 => old.RemovePlaybackInfoChanged(tok),
                _ => old.RemoveTimelinePropertiesChanged(tok),
            };
        }
    }
    let Some(mgr) = st.mgr.clone() else { return };
    let cur = mgr.GetCurrentSession().ok();
    if let Some(s) = &cur {
        if let Ok(t) = s.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
            refresh();
            Ok(())
        })) {
            st.tokens.push((0, t));
        }
        if let Ok(t) = s.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
            refresh();
            Ok(())
        })) {
            st.tokens.push((1, t));
        }
        if let Ok(t) = s.TimelinePropertiesChanged(&TypedEventHandler::new(|_, _| {
            refresh();
            Ok(())
        })) {
            st.tokens.push((2, t));
        }
    }
    st.session = cur;
}

/// Starts listening. Returns false if the API is not available on this Windows build.
pub fn start(hwnd: isize, msg: u32) -> bool {
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.hwnd = hwnd;
        st.msg = msg;
        if st.started {
            return true;
        }
        st.started = true;
    }
    let op: IAsyncOperation<GlobalSystemMediaTransportControlsSessionManager> = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
        Ok(op) => op,
        Err(e) => {
            wlog!("media: GlobalSystemMediaTransportControlsSessionManager unavailable ({e}); media widget hidden");
            return false;
        }
    };
    let r = op.SetCompleted(&AsyncOperationCompletedHandler::new(|op: Option<&IAsyncOperation<GlobalSystemMediaTransportControlsSessionManager>>, status| {
        if status != AsyncStatus::Completed {
            wlog!("media: RequestAsync did not complete ({:?})", status.0);
            return Ok(());
        }
        let Some(op) = op else { return Ok(()) };
        let mgr = op.GetResults()?;
        let _ = mgr.CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
            bind_session();
            refresh();
            Ok(())
        }));
        let _ = mgr.SessionsChanged(&TypedEventHandler::new(|_, _| {
            bind_session();
            refresh();
            Ok(())
        }));
        STATE.lock().unwrap_or_else(|e| e.into_inner()).mgr = Some(mgr);
        bind_session();
        refresh();
        wlog_once!("media_ok", "media: session manager ready");
        Ok(())
    }));
    if let Err(e) = r {
        wlog!("media: SetCompleted failed: {e}");
        return false;
    }
    {
        let mut g = INFO.lock().unwrap_or_else(|e| e.into_inner());
        g.available = true;
    }
    true
}

pub enum Cmd {
    Prev,
    Toggle,
    Next,
}

pub fn command(c: Cmd) {
    let s = { STATE.lock().unwrap_or_else(|e| e.into_inner()).session.clone() };
    if let Some(s) = s {
        let r = match c {
            Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
            Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
            Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
        };
        if let Err(e) = r {
            wlog_once!("media_cmd", "media: command failed: {e}");
        }
    }
}
